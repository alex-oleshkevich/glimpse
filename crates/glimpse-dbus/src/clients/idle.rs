use std::collections::{BTreeMap, HashMap};

use super::Properties;
use glimpse_utils::clean;
use serde::{Deserialize, Serialize};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{DeserializeDict, SerializeDict, Type, Value};

use super::follower::{
    Follow, PropertyProvider, Provider, ProviderError, ProviderHandle, REASON, call,
};

pub const GLIMPSE_IDLE_BUS_NAME: &str = "me.aresa.Glimpse.Session.Idle";
pub const GLIMPSE_IDLE_OBJECT_PATH: &str = "/me/aresa/Glimpse/Session/Idle";

pub const MAX_INHIBITORS_TOTAL: usize = 128;
const IDENTIFIER: usize = 120;
const HANDLE: usize = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    ScreenSaver,
    Portal,
    Login1,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Login1Mode {
    #[default]
    Block,
    Delay,
    BlockWeak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthKind {
    Ready,
    Degraded,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InhibitionTargets {
    pub idle: bool,
    pub suspend: bool,
    pub shutdown: bool,
    pub lid_switch: bool,
    pub power_key: bool,
    pub suspend_key: bool,
    pub hibernate_key: bool,
}

impl InhibitionTargets {
    pub const NONE: Self = Self {
        idle: false,
        suspend: false,
        shutdown: false,
        lid_switch: false,
        power_key: false,
        suspend_key: false,
        hibernate_key: false,
    };

    pub fn idle_only() -> Self {
        Self {
            idle: true,
            ..Self::NONE
        }
    }

    pub fn manual_hold() -> Self {
        Self {
            idle: true,
            suspend: true,
            ..Self::NONE
        }
    }

    pub fn from_login1_what(what: &str) -> Self {
        let mut targets = Self::NONE;
        for token in what.split(':') {
            match token {
                "idle" => targets.idle = true,
                "sleep" => targets.suspend = true,
                "shutdown" => targets.shutdown = true,
                "handle-lid-switch" => targets.lid_switch = true,
                "handle-power-key" => targets.power_key = true,
                "handle-suspend-key" => targets.suspend_key = true,
                "handle-hibernate-key" => targets.hibernate_key = true,
                _ => {}
            }
        }
        targets
    }

    pub fn from_portal_flags(flags: u32) -> Self {
        Self {
            idle: flags & 0x8 != 0,
            suspend: flags & 0x4 != 0,
            shutdown: flags & 0x1 != 0,
            ..Self::NONE
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdleInhibitorSource {
    pub kind: SourceKind,
    pub cookie: u32,
    pub app_id: String,
    pub request_handle: String,
    pub pid: u32,
    pub uid: u32,
    pub mode: Login1Mode,
}

impl IdleInhibitorSource {
    fn base(kind: SourceKind) -> Self {
        Self {
            kind,
            cookie: 0,
            app_id: String::new(),
            request_handle: String::new(),
            pid: 0,
            uid: 0,
            mode: Login1Mode::default(),
        }
    }

    pub fn screen_saver(cookie: u32) -> Self {
        Self {
            cookie,
            ..Self::base(SourceKind::ScreenSaver)
        }
    }

    pub fn portal(request_handle: impl Into<String>, app_id: impl Into<String>) -> Self {
        Self {
            request_handle: request_handle.into(),
            app_id: app_id.into(),
            ..Self::base(SourceKind::Portal)
        }
    }

    pub fn login1(pid: u32, uid: u32, mode: Login1Mode) -> Self {
        Self {
            pid,
            uid,
            mode,
            ..Self::base(SourceKind::Login1)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdleInhibitorRecord {
    pub id: u64,
    pub who: String,
    pub why: String,
    pub bus_name: String,
    pub process_name: String,
    pub source: IdleInhibitorSource,
    pub targets: InhibitionTargets,
    pub can_release: bool,
    pub added_at_unix: u64,
}

impl IdleInhibitorRecord {
    pub fn owned_by(&self, owner: &str) -> bool {
        (!self.bus_name.is_empty() && self.bus_name == owner)
            || (!self.source.app_id.is_empty() && self.source.app_id == owner)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendHealth {
    pub kind: HealthKind,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InhibitorsHealth {
    pub screen_saver: BackendHealth,
    pub portal: BackendHealth,
    pub login1: BackendHealth,
    pub wayland: BackendHealth,
}

impl Default for InhibitorsHealth {
    fn default() -> Self {
        Self::unknown()
    }
}

impl InhibitorsHealth {
    pub(crate) fn unknown() -> Self {
        let health = BackendHealth {
            kind: HealthKind::Unsupported,
            message: String::new(),
        };
        Self {
            screen_saver: health.clone(),
            portal: health.clone(),
            login1: health.clone(),
            wayland: health,
        }
    }
}

#[derive(Debug, Clone, PartialEq, SerializeDict, DeserializeDict, Type, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct SourceWire {
    pub kind: String,
    pub cookie: Option<u32>,
    pub app_id: Option<String>,
    pub request_handle: Option<String>,
    pub pid: Option<u32>,
    pub uid: Option<u32>,
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, SerializeDict, DeserializeDict, Type, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct InhibitorWire {
    pub id: u64,
    pub who: String,
    pub why: String,
    pub bus_name: String,
    pub process_name: String,
    pub source: SourceWire,
    pub targets: Vec<String>,
    pub can_release: bool,
    pub added_at_sec: u64,
}

#[derive(Debug, Clone, PartialEq, SerializeDict, DeserializeDict, Type, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct BackendWire {
    pub kind: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, SerializeDict, DeserializeDict, Type, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct HealthWire {
    pub screen_saver: BackendWire,
    pub portal: BackendWire,
    pub login1: BackendWire,
    pub wayland: BackendWire,
}

#[derive(Debug, Clone, PartialEq, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct IdleSnapshot {
    pub inhibitors: Vec<InhibitorWire>,
    pub hold_expiries: HashMap<u64, u64>,
    pub health: HealthWire,
}

impl From<IdleInhibitorRecord> for InhibitorWire {
    fn from(record: IdleInhibitorRecord) -> Self {
        let source = record.source;
        let portal = source.kind == SourceKind::Portal;
        let login = source.kind == SourceKind::Login1;
        let targets = [
            (record.targets.idle, "idle"),
            (record.targets.suspend, "suspend"),
            (record.targets.shutdown, "shutdown"),
            (record.targets.lid_switch, "lid-switch"),
            (record.targets.power_key, "power-key"),
            (record.targets.suspend_key, "suspend-key"),
            (record.targets.hibernate_key, "hibernate-key"),
        ]
        .into_iter()
        .filter(|(set, _)| *set)
        .map(|(_, token)| token.to_owned())
        .collect();
        Self {
            id: record.id,
            who: record.who,
            why: record.why,
            bus_name: record.bus_name,
            process_name: record.process_name,
            source: SourceWire {
                kind: match source.kind {
                    SourceKind::ScreenSaver => "screen-saver",
                    SourceKind::Portal => "portal",
                    SourceKind::Login1 => "login1",
                }
                .to_owned(),
                cookie: (source.kind == SourceKind::ScreenSaver).then_some(source.cookie),
                app_id: portal.then_some(source.app_id),
                request_handle: portal.then_some(source.request_handle),
                pid: login.then_some(source.pid),
                uid: login.then_some(source.uid),
                mode: login.then(|| {
                    match source.mode {
                        Login1Mode::Block => "block",
                        Login1Mode::Delay => "delay",
                        Login1Mode::BlockWeak => "block-weak",
                    }
                    .to_owned()
                }),
            },
            targets,
            can_release: record.can_release,
            added_at_sec: record.added_at_unix,
        }
    }
}

impl TryFrom<InhibitorWire> for IdleInhibitorRecord {
    type Error = String;

    fn try_from(record: InhibitorWire) -> Result<Self, String> {
        let source = record.source;
        let source = match source.kind.as_str() {
            "screen-saver" => {
                IdleInhibitorSource::screen_saver(source.cookie.ok_or("missing Cookie")?)
            }
            "portal" => IdleInhibitorSource::portal(
                clean(
                    &source.request_handle.ok_or("missing RequestHandle")?,
                    HANDLE,
                ),
                clean(&source.app_id.ok_or("missing AppId")?, IDENTIFIER),
            ),
            "login1" => IdleInhibitorSource::login1(
                source.pid.ok_or("missing Pid")?,
                source.uid.ok_or("missing Uid")?,
                match source.mode.as_deref() {
                    Some("block") => Login1Mode::Block,
                    Some("delay") => Login1Mode::Delay,
                    Some("block-weak") => Login1Mode::BlockWeak,
                    _ => return Err("invalid login1 mode".into()),
                },
            ),
            _ => return Err("invalid inhibitor source".into()),
        };
        let mut targets = InhibitionTargets::NONE;
        for token in record.targets {
            match token.as_str() {
                "idle" => targets.idle = true,
                "suspend" => targets.suspend = true,
                "shutdown" => targets.shutdown = true,
                "lid-switch" => targets.lid_switch = true,
                "power-key" => targets.power_key = true,
                "suspend-key" => targets.suspend_key = true,
                "hibernate-key" => targets.hibernate_key = true,
                _ => return Err("invalid inhibitor target".into()),
            }
        }
        Ok(Self {
            id: record.id,
            who: clean(&record.who, IDENTIFIER),
            why: clean(&record.why, REASON),
            bus_name: clean(&record.bus_name, HANDLE),
            process_name: clean(&record.process_name, IDENTIFIER),
            source,
            targets,
            can_release: record.can_release,
            added_at_unix: record.added_at_sec,
        })
    }
}

impl From<BackendHealth> for BackendWire {
    fn from(health: BackendHealth) -> Self {
        Self {
            kind: match health.kind {
                HealthKind::Ready => "ready",
                HealthKind::Degraded => "degraded",
                HealthKind::Unsupported => "unsupported",
            }
            .to_owned(),
            message: health.message,
        }
    }
}

impl TryFrom<BackendWire> for BackendHealth {
    type Error = String;

    fn try_from(health: BackendWire) -> Result<Self, String> {
        Ok(Self {
            kind: match health.kind.as_str() {
                "ready" => HealthKind::Ready,
                "degraded" => HealthKind::Degraded,
                "unsupported" => HealthKind::Unsupported,
                _ => return Err("invalid backend health".into()),
            },
            message: clean(&health.message, REASON),
        })
    }
}

impl From<InhibitorsHealth> for HealthWire {
    fn from(health: InhibitorsHealth) -> Self {
        Self {
            screen_saver: health.screen_saver.into(),
            portal: health.portal.into(),
            login1: health.login1.into(),
            wayland: health.wayland.into(),
        }
    }
}

impl TryFrom<HealthWire> for InhibitorsHealth {
    type Error = String;

    fn try_from(health: HealthWire) -> Result<Self, String> {
        Ok(Self {
            screen_saver: health.screen_saver.try_into()?,
            portal: health.portal.try_into()?,
            login1: health.login1.try_into()?,
            wayland: health.wayland.try_into()?,
        })
    }
}

#[zbus::proxy(
    interface = "me.aresa.Glimpse.Session.Idle1",
    default_service = "me.aresa.Glimpse.Session.Idle",
    default_path = "/me/aresa/Glimpse/Session/Idle"
)]
pub trait Idle1 {
    fn hold(&self, seconds: u32) -> zbus::Result<u64>;
    fn release(&self, id: u64) -> zbus::Result<()>;
}

pub type IdleProvider = Provider<IdleProviderState>;
pub type IdleProviderHandle = ProviderHandle<IdleProviderState>;

#[derive(Debug, Clone, PartialEq)]
pub struct IdleProviderState {
    pub inhibitors: Vec<IdleInhibitorRecord>,
    pub hold_expiries: BTreeMap<u64, u64>,
    pub health: InhibitorsHealth,
    pub available: bool,
    pub reason: Option<String>,
    pub owner: bool,
}

impl Follow for IdleProviderState {
    type Proxy = Idle1Proxy<'static>;
    type Error = IdleProviderError;

    const NAME: &'static str = "idle";

    fn lost(reason: String, previous: Option<&Self>) -> Self {
        Self {
            inhibitors: Vec::new(),
            hold_expiries: BTreeMap::new(),
            health: previous.map_or_else(InhibitorsHealth::unknown, |state| state.health.clone()),
            available: false,
            reason: Some(reason),
            owner: false,
        }
    }

    fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum IdleProviderError {
    #[error("idle provider unavailable: {0}")]
    Unavailable(String),
    #[error("idle provider call timed out")]
    TimedOut,
    #[error("idle inhibitor already gone")]
    UnknownObject,
    #[error("idle provider call failed: {0}")]
    Call(String),
}

impl ProviderError for IdleProviderError {
    fn unavailable(reason: String) -> Self {
        Self::Unavailable(reason)
    }

    fn timed_out() -> Self {
        Self::TimedOut
    }

    fn call(reason: String) -> Self {
        Self::Call(reason)
    }

    fn named(name: &str, _: String) -> Option<Self> {
        (name == "org.freedesktop.DBus.Error.UnknownObject").then_some(Self::UnknownObject)
    }

    fn typed(error: &zbus::Error) -> Option<Self> {
        matches!(error, zbus::Error::FDO(error) if matches!(**error, zbus::fdo::Error::UnknownObject(_)))
            .then_some(Self::UnknownObject)
    }
}

impl Idle1Proxy<'_> {
    pub async fn snapshot(&self) -> zbus::Result<IdleProviderState> {
        IdleProviderState::decode(super::get_all(self.inner()).await?).map_err(zbus::Error::Failure)
    }
}

impl PropertyProvider for IdleProviderState {
    const BUS_NAME: &'static str = GLIMPSE_IDLE_BUS_NAME;

    async fn build(
        connection: &zbus::Connection,
        owner: zbus::names::OwnedUniqueName,
    ) -> zbus::Result<Self::Proxy> {
        Idle1Proxy::builder(connection)
            .destination(owner)?
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    fn decode(snapshot: Properties) -> Result<Self, String> {
        let wire =
            IdleSnapshot::try_from(Value::from(snapshot)).map_err(|error| error.to_string())?;
        let inhibitors = wire
            .inhibitors
            .into_iter()
            .take(MAX_INHIBITORS_TOTAL)
            .map(IdleInhibitorRecord::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            hold_expiries: inhibitors
                .iter()
                .filter_map(|record| {
                    wire.hold_expiries
                        .get(&record.id)
                        .map(|expiry| (record.id, *expiry))
                })
                .collect(),
            inhibitors,
            health: wire.health.try_into()?,
            available: true,
            reason: None,
            owner: true,
        })
    }
}

impl IdleProviderHandle {
    pub async fn hold(&self, seconds: u32) -> Result<u64, IdleProviderError> {
        tracing::debug!(seconds, "requesting idle hold");
        call(self.proxy().await?.hold(seconds)).await
    }

    pub async fn release(&self, id: u64) -> Result<(), IdleProviderError> {
        tracing::debug!(id, "releasing idle hold");
        call(self.proxy().await?.release(id)).await
    }
}

pub fn manual_holds(records: &[IdleInhibitorRecord]) -> Vec<&IdleInhibitorRecord> {
    records
        .iter()
        .filter(|record| {
            record.can_release
                && record.source.kind == SourceKind::Login1
                && record.who == "glimpse-idle"
                && record.why == "Manual hold"
        })
        .collect()
}

pub fn hold_ids_to_release(snapshot: &[IdleInhibitorRecord], keep: Option<u64>) -> Vec<u64> {
    let mut ids: Vec<_> = manual_holds(snapshot)
        .into_iter()
        .map(|record| record.id)
        .filter(|id| Some(*id) != keep)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

pub fn release_result(result: Result<(), IdleProviderError>) -> Result<(), IdleProviderError> {
    match result {
        Err(IdleProviderError::UnknownObject) => Ok(()),
        result => result,
    }
}

pub fn keep_awake_available(state: &IdleProviderState) -> bool {
    state.available && state.health.login1.kind == HealthKind::Ready
}

#[cfg(test)]
#[path = "../../tests/unit/clients/idle.rs"]
pub(crate) mod tests;
