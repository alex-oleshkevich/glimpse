use chrono::{DateTime, Utc};
use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio_util::task::AbortOnDropHandle;
use zbus::proxy::CacheProperties;

use super::follower::{
    Follow, PropertyProvider, Provider, ProviderError, ProviderHandle, bounded, call, owner_lost,
};
use super::weather::GeoCoordinates;
use super::{Properties, changes, get_all, required};

pub const GLIMPSE_SETTINGS_BUS_NAME: &str = "me.aresa.Glimpse.Settings";
pub const GLIMPSE_SETTINGS_OBJECT_PATH: &str = "/me/aresa/Glimpse/Settings";

#[derive(Debug, PartialEq)]
pub struct Status<T> {
    pub available: bool,
    pub value: T,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Light,
    Dark,
}

impl Mode {
    pub fn code(self) -> u32 {
        match self {
            Self::Light => 1,
            Self::Dark => 2,
        }
    }

    pub fn decode(code: u32) -> Result<Option<Self>, String> {
        match code {
            0 => Ok(None),
            1 => Ok(Some(Self::Light)),
            2 => Ok(Some(Self::Dark)),
            _ => Err(format!("invalid desktop mode {code}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModeStatus {
    pub policy: ModePolicy,
    pub requested: Option<Mode>,
    pub observed: Option<Mode>,
    pub temporary: Option<Mode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModePolicy {
    Sun,
    Light,
    Dark,
    External,
}

impl ModePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sun => "sun",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::External => "external",
        }
    }

    pub fn decode(value: &str) -> Result<Self, String> {
        match value {
            "sun" => Ok(Self::Sun),
            "light" => Ok(Self::Light),
            "dark" => Ok(Self::Dark),
            "external" => Ok(Self::External),
            _ => Err("invalid desktop color-scheme policy".into()),
        }
    }
}

pub fn decode_mode(properties: &Properties) -> Result<Status<ModeStatus>, String> {
    let available = required(properties, "ModeAvailable")?;
    let reason = glimpse_utils::clean(required(properties, "ModeReason")?, 240);
    if available && !reason.is_empty() {
        return Err("an available desktop mode carries an error".to_owned());
    }
    Ok(Status {
        available,
        value: ModeStatus {
            policy: ModePolicy::decode(required(properties, "Policy")?)?,
            requested: Mode::decode(required(properties, "Requested")?)?,
            observed: Mode::decode(required(properties, "Observed")?)?,
            temporary: Mode::decode(required(properties, "Temporary")?)?,
        },
        reason,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SolarPhase {
    Day,
    Night,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolarStatus {
    pub phase: SolarPhase,
    #[serde(default)]
    pub next_change: Option<DateTime<Utc>>,
}

#[zbus::proxy(
    interface = "me.aresa.Glimpse.Settings1",
    default_service = "me.aresa.Glimpse.Settings",
    default_path = "/me/aresa/Glimpse/Settings"
)]
pub trait Settings1 {
    fn set_temporary_mode(&self, mode: u32) -> zbus::Result<()>;

    fn resume(&self) -> zbus::Result<()>;
}

pub type ModeProvider = Provider<ModeProviderState>;
pub type ModeProviderHandle = ProviderHandle<ModeProviderState>;

#[derive(Debug, Clone, PartialEq)]
pub struct ModeProviderState {
    pub current: Option<ModeStatus>,
    pub unavailable: Option<String>,
}

impl Follow for ModeProviderState {
    type Proxy = Settings1Proxy<'static>;
    type Error = SettingsProviderError;

    const NAME: &'static str = "desktop mode";

    fn lost(reason: String, _: Option<&Self>) -> Self {
        Self {
            current: None,
            unavailable: Some(reason),
        }
    }

    fn reason(&self) -> Option<&str> {
        self.unavailable.as_deref()
    }
}

impl PropertyProvider for ModeProviderState {
    const BUS_NAME: &'static str = GLIMPSE_SETTINGS_BUS_NAME;

    async fn build(
        connection: &zbus::Connection,
        owner: zbus::names::OwnedUniqueName,
    ) -> zbus::Result<Self::Proxy> {
        Settings1Proxy::builder(connection)
            .destination(owner)?
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    fn decode(snapshot: Properties) -> Result<Self, String> {
        let status = decode_mode(&snapshot)?;
        Ok(Self {
            current: status.available.then_some(status.value),
            unavailable: (!status.available).then_some(status.reason),
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsProviderError {
    #[error("settings provider unavailable: {0}")]
    Unavailable(String),
    #[error("settings provider call timed out")]
    TimedOut,
    #[error("settings provider call failed: {0}")]
    Call(String),
}

impl ProviderError for SettingsProviderError {
    fn unavailable(reason: String) -> Self {
        Self::Unavailable(reason)
    }

    fn timed_out() -> Self {
        Self::TimedOut
    }

    fn call(reason: String) -> Self {
        Self::Call(reason)
    }

    fn named(_: &str, _: String) -> Option<Self> {
        None
    }
}

impl ModeProviderHandle {
    pub async fn set_temporary_mode(&self, mode: Mode) -> Result<(), SettingsProviderError> {
        call(self.proxy().await?.set_temporary_mode(mode.code())).await
    }
}

pub struct SettingsProvider {
    state: watch::Receiver<Option<SolarStatus>>,
    location: watch::Receiver<Option<GeoCoordinates>>,
    task: AbortOnDropHandle<()>,
}

impl SettingsProvider {
    pub fn start(connection: zbus::Connection) -> Self {
        let (updates, state) = watch::channel(None);
        let (locations, location) = watch::channel(None);
        let task = AbortOnDropHandle::new(tokio::spawn(follow(connection, updates, locations)));
        Self {
            state,
            location,
            task,
        }
    }

    pub fn subscribe(&self) -> watch::Receiver<Option<SolarStatus>> {
        self.state.clone()
    }

    pub fn subscribe_location(&self) -> watch::Receiver<Option<GeoCoordinates>> {
        self.location.clone()
    }

    pub async fn shutdown(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}

pub fn decode_geolocation(
    properties: &Properties,
) -> Result<Status<Option<GeoCoordinates>>, String> {
    let available: bool = required(properties, "HasFix")?;
    let latitude = required(properties, "Latitude")?;
    let longitude = required(properties, "Longitude")?;
    let reason = glimpse_utils::clean(required(properties, "LocationReason")?, 240);
    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
        return Err("geolocation coordinates are out of range".to_owned());
    }
    Ok(Status {
        available,
        value: available.then_some(GeoCoordinates {
            latitude,
            longitude,
        }),
        reason,
    })
}

pub fn decode_solar(properties: &Properties) -> Result<Status<Option<SolarStatus>>, String> {
    let available = required(properties, "SolarAvailable")?;
    let phase: u32 = required(properties, "Phase")?;
    let next_change: i64 = required(properties, "NextChangeUsec")?;
    let reason = glimpse_utils::clean(required(properties, "SolarReason")?, 240);
    let value = match (available, phase) {
        (false, 0) => None,
        (true, 1 | 2) => {
            if !reason.is_empty() {
                return Err("an available solar phase carries an error".to_owned());
            }
            Some(SolarStatus {
                phase: if phase == 1 {
                    SolarPhase::Day
                } else {
                    SolarPhase::Night
                },
                next_change: match next_change {
                    0 => None,
                    timestamp => Some(super::epoch(timestamp)?),
                },
            })
        }
        _ => return Err(format!("invalid solar phase {phase}")),
    };
    Ok(Status {
        available,
        value,
        reason,
    })
}

fn publish<T: PartialEq>(updates: &watch::Sender<Option<T>>, snapshot: Result<Option<T>, String>) {
    let next = snapshot.unwrap_or_else(|reason| {
        tracing::debug!(
            reason = glimpse_utils::clean(&reason, 240),
            "settings state unavailable"
        );
        None
    });
    updates.send_if_modified(|current| {
        if *current == next {
            false
        } else {
            *current = next;
            true
        }
    });
}

async fn follow(
    connection: zbus::Connection,
    updates: watch::Sender<Option<SolarStatus>>,
    locations: watch::Sender<Option<GeoCoordinates>>,
) {
    let dbus = match zbus::fdo::DBusProxy::new(&connection).await {
        Ok(dbus) => dbus,
        Err(error) => {
            tracing::warn!(%error, "cannot observe the settings provider");
            return;
        }
    };
    let mut owners = match super::owners(&dbus, GLIMPSE_SETTINGS_BUS_NAME).await {
        Ok(owners) => owners,
        Err(error) => {
            tracing::warn!(%error, "cannot observe settings owner changes");
            return;
        }
    };
    let mut retry_delay = super::RetryDelay::default();
    let mut initial = true;

    loop {
        let owner = super::provider_owner(
            &dbus,
            &mut owners,
            GLIMPSE_SETTINGS_BUS_NAME,
            initial,
            &mut retry_delay,
        )
        .await;
        initial = false;
        let Some(owner) = (match owner {
            Ok(owner) => owner,
            Err(error) => {
                tracing::debug!(%error, "settings unavailable");
                continue;
            }
        }) else {
            return;
        };
        let follow = async {
            let proxy = bounded(
                Settings1Proxy::builder(&connection)
                    .destination(owner)?
                    .cache_properties(CacheProperties::No)
                    .build(),
            )
            .await?;
            let mut changes = bounded(changes(proxy.inner())).await?;
            loop {
                let properties = bounded(get_all(proxy.inner())).await?;
                retry_delay.reset();
                publish(
                    &updates,
                    decode_solar(&properties).map(|status| status.value),
                );
                publish(
                    &locations,
                    decode_geolocation(&properties).map(|status| status.value),
                );
                if changes.next().await.is_none() {
                    return Err::<(), _>(zbus::Error::Failure("settings stream ended".into()));
                }
            }
        };
        tokio::select! {
            biased;
            _ = owner_lost(&mut owners) => {}
            result = follow => if let Err(error) = result {
                tracing::debug!(%error, "settings unavailable");
            }
        }
        publish(&updates, Ok(None));
        publish(&locations, Ok(None));
    }
}

#[cfg(test)]
#[path = "../../tests/unit/clients/settings.rs"]
pub(crate) mod tests;
