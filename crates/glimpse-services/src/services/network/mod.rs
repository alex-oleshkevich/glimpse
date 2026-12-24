mod call;
mod failure;
mod options;
mod source;

use std::collections::{BTreeMap, HashMap};

use tokio::sync::oneshot;
use zbus::zvariant::OwnedValue;

use glimpse_dbus::network_manager as nm;

use crate::{
    context::Ctx,
    publisher::Publisher,
    service::{CommandError, Input, Service},
    subscription::Sub,
};

pub(crate) type Properties = HashMap<String, OwnedValue>;
pub(crate) type Interfaces = HashMap<String, Properties>;
pub use failure::{Action, Failure};
pub use options::{Change, Mac, Method, Options};

pub(crate) type Objects = BTreeMap<String, Interfaces>;
pub(crate) type Profiles = BTreeMap<String, nm::Profile>;

const WATCHED: &[&str] = &[
    "AddressData",
    "Ip4Config",
    "ActiveAccessPoint",
    "ActiveConnection",
    "AccessPoints",
    "Carrier",
    "Connectivity",
    "Default",
    "Devices",
    "ActiveConnections",
    "Flags",
    "Frequency",
    "Id",
    "Ip4Connectivity",
    "Managed",
    "Metered",
    "NetworkingEnabled",
    "PrimaryConnection",
    "RsnFlags",
    "Speed",
    "Ssid",
    "State",
    "StateReason",
    "Strength",
    "Type",
    "Uuid",
    "Vpn",
    "VpnState",
    "WirelessEnabled",
    "WirelessHardwareEnabled",
    "WpaFlags",
];

pub fn relevant(changed: &Properties, invalidated: &[String]) -> bool {
    changed.keys().any(|key| WATCHED.contains(&key.as_str()))
        || invalidated
            .iter()
            .any(|key| WATCHED.contains(&key.as_str()))
}

const WIFI_BANDS: [&str; 5] = [
    "network-wireless-signal-none-symbolic",
    "network-wireless-signal-weak-symbolic",
    "network-wireless-signal-ok-symbolic",
    "network-wireless-signal-good-symbolic",
    "network-wireless-signal-excellent-symbolic",
];

const ACQUIRING: &str = "network-wireless-acquiring-symbolic";
const DISABLED: &str = "network-wireless-disabled-symbolic";
const BLOCKED: &str = "network-wireless-hardware-disabled-symbolic";
const OFFLINE: &str = "network-offline-symbolic";
const NO_ROUTE: &str = "network-wireless-no-route-symbolic";
const WIRED: &str = "network-wired-symbolic";
const WIRED_NO_ROUTE: &str = "network-wired-no-route-symbolic";
const VPN: &str = "network-vpn-symbolic";
const NOT_CONNECTED: &str = "network-wireless-offline-symbolic";

fn band_icon(strength: u8) -> &'static str {
    WIFI_BANDS[nm::Strength::band(strength) as usize]
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NetworkId(String);

impl NetworkId {
    pub fn new(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    Connecting,
    Disconnecting,
    Forgetting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Radio {
    pub enabled: bool,
    pub hardware_enabled: bool,
}

impl Radio {
    pub fn blocked(self) -> bool {
        !self.hardware_enabled
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    pub id: NetworkId,
    pub ssid: Option<String>,
    pub bssid: Option<String>,
    pub strength: u8,
    pub band: nm::Band,
    pub security: nm::Security,
    pub active: bool,
    pub saved: Option<NetworkId>,
    pub address: Option<String>,
    pub busy: Option<Busy>,
    pub failure: Option<Failure>,
}

impl Access {
    pub fn icon_name(&self) -> &'static str {
        band_icon(self.strength)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    pub id: NetworkId,
    pub interface: String,
    pub usb: bool,
    pub hotspot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hotspot {
    pub profile: NetworkId,
    pub name: String,
    pub device: Option<NetworkId>,
    pub failure: Option<Failure>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Share {
    pub ssid: String,
    pub password: Option<String>,
    pub hidden: bool,
}

impl std::fmt::Debug for Share {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Share")
            .field("ssid", &self.ssid)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub id: NetworkId,
    pub name: Option<String>,
    pub ssid: Option<String>,
    pub kind: String,
    pub uuid: Option<String>,
    pub security: nm::Security,
    pub autoconnect: bool,
    pub in_range: bool,
    pub active: bool,
    pub busy: Option<Busy>,
    pub failure: Option<Failure>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wired {
    pub id: NetworkId,
    pub name: String,
    pub carrier: bool,
    pub speed: Option<u32>,
    pub active: bool,
    pub address: Option<String>,
    pub busy: Option<Busy>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vpn {
    pub id: NetworkId,
    pub name: String,
    pub kind: String,
    pub state: nm::VpnState,
    pub active: bool,
    pub address: Option<String>,
    pub failure: Option<Failure>,
    pub busy: Option<Busy>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkState {
    pub networking: bool,
    pub wifi: Option<Radio>,
    pub connectivity: nm::Connectivity,
    pub metered: nm::Metered,
    pub primary: Option<String>,
    pub adapters: Vec<Adapter>,
    pub adapter: Option<NetworkId>,
    pub hotspot: Option<Hotspot>,
    pub sign_in: Option<String>,
    pub networks: Vec<Access>,
    pub known: Vec<Saved>,
    pub wired: Vec<Wired>,
    pub vpn: Vec<Vpn>,
    pub scanning: bool,
}

impl NetworkState {
    pub fn connected(&self) -> Option<&Access> {
        self.networks.iter().find(|network| network.active)
    }

    pub fn reaches_the_internet(&self) -> bool {
        self.connectivity.reaches_the_internet()
    }

    pub fn icon_name(&self) -> Option<&'static str> {
        if !self.networking {
            return Some(OFFLINE);
        }

        if self.wired.iter().any(|one| one.active) {
            return Some(match self.reaches_the_internet() {
                true => WIRED,
                false => WIRED_NO_ROUTE,
            });
        }

        let radio = self.wifi?;
        if radio.blocked() {
            return Some(BLOCKED);
        }
        if !radio.enabled {
            return Some(DISABLED);
        }
        if self.networks.iter().any(|one| one.busy.is_some()) {
            return Some(ACQUIRING);
        }

        match self.connected() {
            Some(network) => Some(match self.reaches_the_internet() {
                true => band_icon(network.strength),
                false => NO_ROUTE,
            }),
            None => Some(NOT_CONNECTED),
        }
    }

    pub fn vpn_icon_name(&self, enabled: bool) -> Option<&'static str> {
        (enabled && self.vpn.iter().any(|one| one.active)).then_some(VPN)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    scan_timeout: Option<std::time::Duration>,
    hide_unnamed: bool,
}

impl From<&glimpse_config::Config> for Config {
    fn from(document: &glimpse_config::Config) -> Self {
        Self {
            scan_timeout: (document.network.scan_timeout > 0)
                .then(|| std::time::Duration::from_secs(document.network.scan_timeout)),
            hide_unnamed: document.network.hide_unnamed,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub enum Watch {
    NameOwner,
    Objects(u64),
    ScanDeadline(u64),
}

type Reply<T = ()> = oneshot::Sender<Result<T, NetworkError>>;

#[derive(Debug, thiserror::Error)]
pub enum NetworkError {
    #[error("NetworkManager refused the command: {0:?}")]
    Failed(Failure),
    #[error("the network is unavailable: {0}")]
    Unavailable(String),
    #[error(transparent)]
    Service(#[from] CommandError),
}

impl NetworkError {
    pub fn failure(&self) -> Option<Failure> {
        match self {
            Self::Failed(failure) => Some(*failure),
            _ => None,
        }
    }
}

fn settle(action: Action, outcome: zbus::Result<()>) -> Result<(), NetworkError> {
    let Err(error) = outcome else {
        return Ok(());
    };
    match failure::classify(action, &error) {
        Ok(()) => Ok(()),
        Err(failure) => {
            tracing::warn!(?action, ?failure, %error, "networkmanager refused a command");
            Err(NetworkError::Failed(failure))
        }
    }
}

fn taken<T>(action: Action, outcome: zbus::Result<T>) -> Result<T, NetworkError> {
    outcome.map_err(|error| {
        settle(action, Err(error))
            .err()
            .unwrap_or(NetworkError::Failed(Failure::Unknown))
    })
}

pub enum Command {
    Follow {
        id: NetworkId,
        reply: Reply,
    },
    SetNetworkingEnabled {
        enabled: bool,
        reply: Reply,
    },
    SetWifiEnabled {
        enabled: bool,
        reply: Reply,
    },
    StartScan {
        reply: Reply,
    },
    StopScan {
        reply: Reply,
    },
    ConnectAccessPoint {
        id: NetworkId,
        reply: Reply,
    },
    ConnectHidden {
        ssid: String,
        security: nm::Security,
        reply: Reply,
    },
    ConnectProfile {
        id: NetworkId,
        reply: Reply,
    },
    ConnectDevice {
        id: NetworkId,
        reply: Reply,
    },
    Disconnect {
        id: NetworkId,
        reply: Reply,
    },
    Forget {
        id: NetworkId,
        reply: Reply,
    },
    Options {
        id: NetworkId,
        reply: Reply<Options>,
    },
    Edit {
        id: NetworkId,
        change: Change,
        reply: Reply,
    },
    Share {
        id: NetworkId,
        reply: Reply<Share>,
    },
    StartHotspot {
        name: String,
        password: String,
        reply: Reply,
    },
    ConnectVpn {
        id: NetworkId,
        reply: Reply,
    },
    DisconnectVpn {
        id: NetworkId,
        reply: Reply,
    },
}

pub enum Event {
    Enumerated(Box<Objects>),
    NameOwner(Option<String>),
    OwnerMissed,
    InterfacesAdded {
        path: String,
        interfaces: Interfaces,
    },
    InterfacesRemoved {
        path: String,
        interfaces: Vec<String>,
    },
    PropertiesChanged {
        path: String,
        interface: String,
        changed: Properties,
        invalidated: Vec<String>,
    },
    Profiles(Box<Profiles>),
    Profile {
        path: String,
        profile: Option<nm::Profile>,
    },
    ProfilesChanged(String),
    Settled {
        key: String,
    },
    ScanExpired(u64),
    ActiveStateChanged {
        path: String,
        state: nm::ActiveState,
        reason: u32,
    },
    DeviceStateChanged {
        path: String,
        state: nm::DeviceState,
        reason: u32,
    },
    Unavailable(String),
}

#[derive(Debug, Default)]
struct DeviceRecord {
    properties: nm::DeviceProperties,
    wireless: nm::WirelessProperties,
    wired: nm::WiredProperties,
}

pub struct Network {
    state: Publisher<NetworkState>,
    config: Config,
    generation: u64,
    adopted: bool,
    followed: Option<String>,
    manager: nm::ManagerProperties,
    devices: BTreeMap<String, DeviceRecord>,
    access_points: BTreeMap<String, nm::AccessPointProperties>,
    actives: BTreeMap<String, nm::ActiveProperties>,
    profiles: BTreeMap<String, nm::Profile>,
    reasons: BTreeMap<String, u32>,
    busy: BTreeMap<String, Busy>,
    settings: std::collections::BTreeSet<String>,
    failures: BTreeMap<String, Failure>,
    vpn_states: BTreeMap<String, nm::VpnState>,
    ip4: BTreeMap<String, nm::Ip4ConfigProperties>,
    scan: Option<u64>,
    scans: u64,
    deadline: Option<chrono::DateTime<chrono::Utc>>,
}

pub type NetworkHandle = crate::ServiceEndpoint<Network>;

impl crate::ServiceEndpoint<Network> {
    pub async fn follow(&self, id: NetworkId) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::Follow { id, reply }
        })
        .await?
    }

    pub async fn set_networking_enabled(&self, enabled: bool) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::SetNetworkingEnabled { enabled, reply }
        })
        .await?
    }

    pub async fn set_wifi_enabled(&self, enabled: bool) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::SetWifiEnabled { enabled, reply }
        })
        .await?
    }

    pub async fn start_scan(&self) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::StartScan { reply }
        })
        .await?
    }

    pub async fn stop_scan(&self) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::StopScan { reply }
        })
        .await?
    }

    pub async fn connect_access_point(&self, id: NetworkId) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::ConnectAccessPoint { id, reply }
        })
        .await?
    }

    pub async fn connect_hidden(
        &self,
        ssid: String,
        security: nm::Security,
    ) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::ConnectHidden {
                ssid,
                security,
                reply,
            }
        })
        .await?
    }

    pub async fn connect_profile(&self, id: NetworkId) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::ConnectProfile { id, reply }
        })
        .await?
    }

    pub async fn connect_device(&self, id: NetworkId) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::ConnectDevice { id, reply }
        })
        .await?
    }

    pub async fn disconnect(&self, id: NetworkId) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::Disconnect { id, reply }
        })
        .await?
    }

    pub async fn forget(&self, id: NetworkId) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::Forget { id, reply }
        })
        .await?
    }

    pub async fn set_autoconnect(
        &self,
        id: NetworkId,
        autoconnect: bool,
    ) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::Edit {
                id,
                change: Change::Autoconnect(autoconnect),
                reply,
            }
        })
        .await?
    }

    pub async fn options(&self, id: NetworkId) -> Result<Options, NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::Options { id, reply }
        })
        .await?
    }

    pub async fn edit(&self, id: NetworkId, change: Change) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::Edit { id, change, reply }
        })
        .await?
    }

    pub async fn share(&self, id: NetworkId) -> Result<Share, NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::Share { id, reply }
        })
        .await?
    }

    pub async fn start_hotspot(&self, name: String, password: String) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::StartHotspot {
                name,
                password,
                reply,
            }
        })
        .await?
    }

    pub async fn connect_vpn(&self, id: NetworkId) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::ConnectVpn { id, reply }
        })
        .await?
    }

    pub async fn disconnect_vpn(&self, id: NetworkId) -> Result<(), NetworkError> {
        self.call("network stopped before completing the command", |reply| {
            Command::DisconnectVpn { id, reply }
        })
        .await?
    }
}

fn wanted(device: &nm::DeviceProperties) -> bool {
    device.managed.unwrap_or(false) && device.kind.user_facing()
}

/// Which of two beacons for one SSID the list keeps. The connected one wins even when it is the
/// weaker: the access point in use is often not the strongest in range, and a list that dropped it
/// would report no connection at all while NetworkManager still has one.
fn keeps(held: &Access, point: &Access) -> bool {
    (held.active, held.strength) >= (point.active, point.strength)
}

fn strongest(points: impl Iterator<Item = Access>) -> Vec<Access> {
    let mut best: BTreeMap<String, Access> = BTreeMap::new();
    let mut unnamed: Vec<Access> = Vec::new();

    for point in points {
        match point.ssid.clone() {
            Some(ssid) => match best.get(&ssid) {
                Some(held) if keeps(held, &point) => {}
                _ => {
                    best.insert(ssid, point);
                }
            },
            None => unnamed.push(point),
        }
    }

    let mut all: Vec<Access> = best.into_values().chain(unnamed).collect();
    all.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then(b.strength.cmp(&a.strength))
            .then(a.ssid.cmp(&b.ssid))
    });
    all
}

impl Service for Network {
    const NAME: &'static str = "network";
    type Config = Config;
    type State = NetworkState;
    type Command = Command;
    type Event = Event;
    type Dependencies = ();
    type SubKey = Watch;

    fn initial_state(_: &Self::Config) -> Self::State {
        Self::State::default()
    }

    fn subscriptions(&self) -> Vec<Sub<Self>> {
        let mut subs = vec![
            Sub::stream(Watch::NameOwner, source::name_owner),
            Sub::stream(Watch::Objects(self.generation), source::objects),
        ];
        if let (Some(scan), Some(at)) = (self.scan, self.deadline) {
            subs.push(Sub::deadline(
                Watch::ScanDeadline(scan),
                at,
                Event::ScanExpired(scan),
            ));
        }
        subs
    }

    async fn start(
        ctx: &Ctx<Self>,
        config: Self::Config,
        _dependencies: Self::Dependencies,
    ) -> Self {
        Self {
            state: ctx.publisher(),
            config,
            generation: 0,
            adopted: false,
            followed: None,
            manager: nm::ManagerProperties::default(),
            devices: BTreeMap::new(),
            access_points: BTreeMap::new(),
            actives: BTreeMap::new(),
            profiles: BTreeMap::new(),
            reasons: BTreeMap::new(),
            busy: BTreeMap::new(),
            settings: std::collections::BTreeSet::new(),
            failures: BTreeMap::new(),
            vpn_states: BTreeMap::new(),
            ip4: BTreeMap::new(),
            scan: None,
            scans: 0,
            deadline: None,
        }
    }

    async fn handle(&mut self, ctx: &Ctx<Self>, input: Input<Self>) {
        match input {
            Input::Command(command) => self.run(ctx, command).await,
            Input::Config(config) => {
                self.config = config;
                self.publish();
            }
            Input::Event(Event::Enumerated(objects)) => {
                self.adopted = true;
                let paths = self.adopt(*objects);
                ctx.running();
                self.publish();
                self.load_profiles(ctx, paths);
            }
            Input::Event(Event::Profiles(profiles)) => {
                self.profiles = *profiles;
                self.publish();
            }
            Input::Event(Event::Profile { path, profile }) => {
                if self.settings.contains(&path) {
                    match profile {
                        Some(profile) => self.profiles.insert(path, profile),
                        None => self.profiles.remove(&path),
                    };
                    self.publish();
                }
            }
            Input::Event(Event::ProfilesChanged(path)) => self.load_profile(ctx, path),
            Input::Event(Event::Settled { key }) => {
                self.busy.remove(&key);
                self.publish();
            }
            Input::Event(Event::ScanExpired(scan)) => {
                if self.scan == Some(scan) {
                    self.halt();
                }
            }
            Input::Event(Event::OwnerMissed) => {
                self.generation = self.generation.wrapping_add(1);
                self.adopted = false;
            }
            Input::Event(Event::NameOwner(owner)) => match owner {
                Some(_) => {
                    self.generation = self.generation.wrapping_add(1);
                    self.adopted = false;
                    self.scan = None;
                    self.deadline = None;
                    self.forget_everything();
                    self.publish();
                }
                None => {
                    self.scan = None;
                    self.deadline = None;
                    self.forget_everything();
                    self.publish();
                    ctx.degraded("NetworkManager left the bus");
                }
            },
            Input::Event(Event::InterfacesAdded { path, interfaces }) => {
                let settings = interfaces.contains_key(nm::SETTINGS_CONNECTION1);
                self.absorb(&path, &interfaces);
                self.publish();
                if settings {
                    self.load_profiles(ctx, self.profile_paths());
                }
            }
            Input::Event(Event::InterfacesRemoved { path, interfaces }) => {
                let settings = interfaces.iter().any(|one| one == nm::SETTINGS_CONNECTION1);
                self.remove(&path, &interfaces);
                if settings {
                    self.profiles.remove(&path);
                    self.settings.remove(&path);
                    self.failures.remove(&path);
                }
                self.publish();
            }
            Input::Event(Event::PropertiesChanged {
                path,
                interface,
                changed,
                invalidated,
            }) => {
                if !relevant(&changed, &invalidated) {
                    return;
                }
                self.merge(&path, &interface, &changed);
                if self.scan.is_some() && !self.wireless_usable() {
                    self.halt();
                }
                self.publish();
            }
            Input::Event(Event::ActiveStateChanged {
                path,
                state,
                reason,
            }) => {
                let profile = self
                    .actives
                    .get(&path)
                    .and_then(|one| one.connection.clone());
                match state {
                    nm::ActiveState::Deactivated => {
                        let carried = failure::from_active(reason).err().or_else(|| {
                            self.reasons
                                .get(&path)
                                .copied()
                                .and_then(|earlier| failure::from_active(earlier).err())
                        });
                        if let (Some(profile), Some(failure)) = (profile, carried) {
                            self.failures.insert(profile, failure);
                        }
                        self.reasons.remove(&path);
                        self.actives.remove(&path);
                    }
                    _ => {
                        self.reasons.insert(path.clone(), reason);
                        if let (Some(profile), nm::ActiveState::Activated) = (&profile, state) {
                            self.failures.remove(profile);
                        }
                        if let Some(active) = self.actives.get_mut(&path) {
                            active.state = state;
                        }
                    }
                }
                self.publish();
            }
            Input::Event(Event::DeviceStateChanged {
                path,
                state,
                reason,
            }) => {
                let wireless = self
                    .devices
                    .get(&path)
                    .is_some_and(|record| record.properties.kind == nm::DeviceKind::Wifi);
                if let Some(device) = self.devices.get_mut(&path) {
                    device.properties.state = state;
                    device.properties.reason = reason;
                }
                if state == nm::DeviceState::Failed
                    && let Err(failure) = failure::from_device(reason, wireless)
                    && let Some(profile) = self.attempted(&path)
                {
                    self.failures.insert(profile, failure);
                }
                if state == nm::DeviceState::Activated
                    && let Some(profile) = self.attempted(&path)
                {
                    self.failures.remove(&profile);
                }
                self.publish();
            }
            Input::Event(Event::Unavailable(reason)) => {
                ctx.degraded(reason);
            }
        }
    }
}

async fn fetch_profile(connection: &zbus::Connection, path: &str) -> Option<nm::Profile> {
    let proxy = nm::SettingsConnectionProxy::builder(connection)
        .path(path.to_owned())
        .ok()?
        .build()
        .await
        .ok()?;
    let settings = proxy.get_settings().await.ok()?;
    Some(nm::decode_profile(&settings))
}

impl Network {
    fn forget_everything(&mut self) {
        self.manager = nm::ManagerProperties::default();
        self.devices.clear();
        self.access_points.clear();
        self.actives.clear();
        self.profiles.clear();
        self.reasons.clear();
        self.busy.clear();
        self.settings.clear();
        self.failures.clear();
        self.vpn_states.clear();
        self.ip4.clear();
    }

    fn adopt(&mut self, objects: Objects) -> Vec<String> {
        let mut profiles = std::mem::take(&mut self.profiles);
        let mut failures = std::mem::take(&mut self.failures);
        self.forget_everything();
        for (path, interfaces) in objects {
            self.absorb(&path, &interfaces);
        }
        profiles.retain(|path, _| self.settings.contains(path));
        failures.retain(|path, _| self.settings.contains(path));
        (self.profiles, self.failures) = (profiles, failures);
        self.profile_paths()
    }

    fn profile_paths(&self) -> Vec<String> {
        self.settings.iter().cloned().collect()
    }

    fn load_profiles(&self, ctx: &Ctx<Self>, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let Ok(connection) = ctx.system_bus().cloned() else {
            return;
        };
        ctx.spawn_detached(move |ctx| async move {
            let mut profiles = BTreeMap::new();
            for path in paths {
                if let Some(profile) = fetch_profile(&connection, &path).await {
                    profiles.insert(path, profile);
                }
            }
            let _ = ctx
                .events()
                .send(Input::Event(Event::Profiles(Box::new(profiles))))
                .await;
        });
    }

    fn load_profile(&self, ctx: &Ctx<Self>, path: String) {
        let Ok(connection) = ctx.system_bus().cloned() else {
            return;
        };
        ctx.spawn_detached(move |ctx| async move {
            let profile = fetch_profile(&connection, &path).await;
            let _ = ctx
                .events()
                .send(Input::Event(Event::Profile { path, profile }))
                .await;
        });
    }

    fn absorb(&mut self, path: &str, interfaces: &Interfaces) {
        for (name, properties) in interfaces {
            match name.as_str() {
                nm::MANAGER1 if path == nm::MANAGER => {
                    self.manager = nm::decode_manager(properties);
                }
                nm::DEVICE1 => {
                    let decoded = nm::decode_device(properties);
                    self.devices.entry(path.to_owned()).or_default().properties = decoded;
                }
                nm::WIRELESS1 => {
                    let decoded = nm::decode_wireless(properties);
                    self.devices.entry(path.to_owned()).or_default().wireless = decoded;
                }
                nm::WIRED1 => {
                    let decoded = nm::decode_wired(properties);
                    self.devices.entry(path.to_owned()).or_default().wired = decoded;
                }
                nm::ACCESS_POINT1 => {
                    self.access_points
                        .insert(path.to_owned(), nm::decode_access_point(properties));
                }
                nm::ACTIVE1 => {
                    self.actives
                        .insert(path.to_owned(), nm::decode_active(properties));
                }
                nm::IP4CONFIG1 => {
                    self.ip4
                        .insert(path.to_owned(), nm::decode_ip4_config(properties));
                }
                nm::SETTINGS_CONNECTION1 => {
                    self.settings.insert(path.to_owned());
                }
                _ => {}
            }
        }
    }

    fn remove(&mut self, path: &str, interfaces: &[String]) {
        for name in interfaces {
            match name.as_str() {
                nm::DEVICE1 => {
                    self.devices.remove(path);
                }
                nm::ACCESS_POINT1 => {
                    self.access_points.remove(path);
                }
                nm::ACTIVE1 => {
                    self.actives.remove(path);
                    self.reasons.remove(path);
                    self.vpn_states.remove(path);
                }
                nm::IP4CONFIG1 => {
                    self.ip4.remove(path);
                }
                _ => {}
            }
        }
    }

    fn merge(&mut self, path: &str, interface: &str, changed: &Properties) {
        match interface {
            nm::MANAGER1 if path == nm::MANAGER => {
                let merged = nm::decode_manager(changed);
                let held = &mut self.manager;
                if changed.contains_key("NetworkingEnabled") {
                    held.networking_enabled = merged.networking_enabled;
                }
                if changed.contains_key("WirelessEnabled") {
                    held.wireless_enabled = merged.wireless_enabled;
                }
                if changed.contains_key("WirelessHardwareEnabled") {
                    held.wireless_hardware_enabled = merged.wireless_hardware_enabled;
                }
                if changed.contains_key("Connectivity") {
                    held.connectivity = merged.connectivity;
                }
                if changed.contains_key("Metered") {
                    held.metered = merged.metered;
                }
                if changed.contains_key("PrimaryConnection") {
                    held.primary = merged.primary;
                }
                if changed.contains_key("Devices") {
                    held.devices = merged.devices;
                }
                if changed.contains_key("ActiveConnections") {
                    held.active = merged.active;
                }
            }
            nm::DEVICE1 => {
                if let Some(device) = self.devices.get_mut(path) {
                    let merged = nm::decode_device(changed);
                    if changed.contains_key("State") {
                        device.properties.state = merged.state;
                    }
                    if changed.contains_key("StateReason") {
                        device.properties.reason = merged.reason;
                    }
                    if changed.contains_key("Managed") {
                        device.properties.managed = merged.managed;
                    }
                    if changed.contains_key("Ip4Config") {
                        device.properties.ip4 = merged.ip4;
                    }
                    if changed.contains_key("Metered") {
                        device.properties.metered = merged.metered;
                    }
                    if changed.contains_key("ActiveConnection") {
                        device.properties.active = merged.active;
                    }
                    if changed.contains_key("Ip4Connectivity") {
                        device.properties.connectivity = merged.connectivity;
                    }
                }
            }
            nm::WIRELESS1 => {
                if let Some(device) = self.devices.get_mut(path) {
                    let merged = nm::decode_wireless(changed);
                    if changed.contains_key("AccessPoints") {
                        device.wireless.access_points = merged.access_points;
                    }
                    if changed.contains_key("ActiveAccessPoint") {
                        device.wireless.active_access_point = merged.active_access_point;
                    }
                }
            }
            nm::WIRED1 => {
                if let Some(device) = self.devices.get_mut(path) {
                    let merged = nm::decode_wired(changed);
                    if changed.contains_key("Carrier") {
                        device.wired.carrier = merged.carrier;
                    }
                    if changed.contains_key("Speed") {
                        device.wired.speed = merged.speed;
                    }
                }
            }
            nm::ACCESS_POINT1 => {
                if let Some(point) = self.access_points.get_mut(path) {
                    let merged = nm::decode_access_point(changed);
                    if changed.contains_key("Strength") {
                        point.strength = merged.strength;
                    }
                    if changed.contains_key("Ssid") {
                        point.ssid = merged.ssid;
                        point.raw_ssid = merged.raw_ssid;
                    }
                }
            }
            nm::IP4CONFIG1 => {
                if changed.contains_key("AddressData") {
                    self.ip4
                        .insert(path.to_owned(), nm::decode_ip4_config(changed));
                }
            }
            nm::VPN1 => {
                if let Some(state) = changed.get("VpnState").and_then(|v| u32::try_from(v).ok()) {
                    self.vpn_states
                        .insert(path.to_owned(), nm::VpnState::from_code(state));
                }
            }
            nm::ACTIVE1 => {
                if let Some(active) = self.actives.get_mut(path) {
                    let merged = nm::decode_active(changed);
                    if changed.contains_key("Ip4Config") {
                        active.ip4 = merged.ip4;
                    }
                    if changed.contains_key("State") {
                        active.state = merged.state;
                    }
                    if changed.contains_key("Default") {
                        active.default = merged.default;
                    }
                }
            }
            _ => {}
        }
    }

    fn wireless_usable(&self) -> bool {
        self.wireless_device().is_some()
            && self.manager.wireless_enabled.unwrap_or(false)
            && self.manager.wireless_hardware_enabled.unwrap_or(true)
    }

    fn wireless_device(&self) -> Option<(&String, &DeviceRecord)> {
        let followed = self.followed.as_ref();
        let activated = nm::DeviceState::Activated;
        self.adapters()
            .find(|(path, _)| Some(*path) == followed)
            .or_else(|| {
                self.adapters()
                    .find(|(_, record)| record.properties.state == activated)
            })
            .or_else(|| self.adapters().next())
    }

    fn adapters(&self) -> impl Iterator<Item = (&String, &DeviceRecord)> {
        self.devices.iter().filter(|(_, record)| {
            wanted(&record.properties) && record.properties.kind == nm::DeviceKind::Wifi
        })
    }

    fn usable_profiles(&self) -> impl Iterator<Item = (&String, &nm::Profile)> {
        let here = self
            .wireless_device()
            .and_then(|(_, record)| record.properties.interface.as_deref());
        self.profiles.iter().filter(move |(_, profile)| {
            let bound = profile.interface.as_deref();
            !profile.hotspot && (bound.is_none() || here.is_none() || bound == here)
        })
    }

    fn hotspot(&self) -> Option<Hotspot> {
        let hotspots = self.profiles.iter().filter(|(_, one)| one.hotspot);
        hotspots
            .map(|(path, one)| {
                let found = Hotspot {
                    profile: NetworkId::new(path.clone()),
                    name: one.ssid.clone().unwrap_or_default(),
                    device: self.device_of(path).map(NetworkId::new),
                    failure: self.failures.get(path).copied(),
                };
                (one.timestamp, found)
            })
            .max_by_key(|(used, found)| (found.device.is_some(), *used))
            .map(|(_, found)| found)
    }

    fn sign_in(&self) -> Option<String> {
        let (_, record) = self.wireless_device()?;
        (record.properties.connectivity == nm::Connectivity::Portal)
            .then(|| self.manager.check_uri.clone())
            .flatten()
    }

    fn build(&self) -> NetworkState {
        let wifi = self.wireless_device().map(|_| Radio {
            enabled: self.manager.wireless_enabled.unwrap_or(false),
            hardware_enabled: self.manager.wireless_hardware_enabled.unwrap_or(true),
        });

        let (device_state, point) = self
            .wireless_device()
            .map(|(_, record)| {
                (
                    record.properties.state,
                    record.wireless.active_access_point.clone(),
                )
            })
            .unwrap_or_default();
        let active_point = point
            .clone()
            .filter(|_| device_state == nm::DeviceState::Activated);
        let connecting = matches!(
            device_state,
            nm::DeviceState::Preparing | nm::DeviceState::NeedAuth
        );
        let connecting_point = point.filter(|_| connecting);
        let connecting_profile = self
            .wireless_device()
            .filter(|_| connecting)
            .and_then(|(path, _)| self.attempted(path))
            .map(NetworkId::new);

        let visible = self
            .wireless_device()
            .map(|(_, record)| record.wireless.access_points.clone())
            .unwrap_or_default();
        let wireless_address = self
            .wireless_device()
            .and_then(|(path, _)| self.address_of(path));

        let networks = strongest(visible.iter().filter_map(|path| {
            let point = self.access_points.get(path)?;
            if self.config.hide_unnamed && point.ssid.is_none() {
                return None;
            }
            let saved = self.saved_at(path, point);
            Some(Access {
                id: NetworkId::new(path.clone()),
                ssid: point.ssid.clone(),
                bssid: point.bssid.clone(),
                strength: point.strength,
                band: point.band(),
                security: point.security(),
                active: active_point.as_deref() == Some(path.as_str()),
                address: match active_point.as_deref() == Some(path.as_str()) {
                    true => wireless_address.clone(),
                    false => None,
                },
                busy: self.busy.get(path).copied().or_else(|| {
                    let here = connecting_point.as_deref() == Some(path.as_str())
                        || saved.is_some() && saved == connecting_profile;
                    here.then_some(Busy::Connecting)
                }),
                failure: saved
                    .as_ref()
                    .and_then(|saved| self.failures.get(saved.as_str()).copied()),
                saved,
            })
        }));

        let wired = self
            .devices
            .iter()
            .filter(|(_, record)| {
                wanted(&record.properties) && record.properties.kind == nm::DeviceKind::Ethernet
            })
            .map(|(path, record)| Wired {
                id: NetworkId::new(path.clone()),
                name: record
                    .properties
                    .interface
                    .clone()
                    .unwrap_or_else(|| "ethernet".to_owned()),
                carrier: record.wired.carrier.unwrap_or(false),
                speed: record.wired.speed,
                active: record.properties.state == nm::DeviceState::Activated,
                address: self.address_of(path),
                busy: self.busy.get(path).copied(),
            })
            .collect();

        let vpn = self
            .profiles
            .iter()
            .filter(|(_, profile)| {
                matches!(profile.kind.as_deref(), Some("vpn") | Some("wireguard"))
            })
            .map(|(path, profile)| {
                let active = self
                    .actives
                    .iter()
                    .find(|(_, active)| active.connection.as_deref() == Some(path.as_str()));
                let state = active
                    .and_then(|(active, _)| self.vpn_states.get(active))
                    .copied()
                    .unwrap_or(nm::VpnState::Unknown);
                Vpn {
                    id: NetworkId::new(path.clone()),
                    name: profile.id.clone().unwrap_or_else(|| "VPN".to_owned()),
                    kind: profile.kind.clone().unwrap_or_default(),
                    state,
                    active: state == nm::VpnState::Activated
                        || active
                            .is_some_and(|(_, active)| active.state == nm::ActiveState::Activated),
                    address: self.address_at(active.and_then(|(_, active)| active.ip4.as_deref())),
                    failure: failure::from_vpn(state)
                        .err()
                        .or_else(|| self.failures.get(path).copied()),
                    busy: self.busy.get(path).copied(),
                }
            })
            .collect();

        let seen: Vec<Option<String>> = networks.iter().map(|one| one.ssid.clone()).collect();
        let known = self
            .usable_profiles()
            .filter(|(_, profile)| profile.kind.as_deref() == Some("802-11-wireless"))
            .map(|(path, profile)| Saved {
                id: NetworkId::new(path.clone()),
                name: profile.id.clone(),
                ssid: profile.ssid.clone(),
                kind: profile.kind.clone().unwrap_or_default(),
                uuid: profile.uuid.clone(),
                security: nm::Security::of_profile(profile.key_mgmt.as_deref()),
                autoconnect: profile.autoconnect,
                in_range: seen.iter().any(|ssid| ssid == &profile.ssid),
                active: self
                    .actives
                    .values()
                    .any(|active| active.connection.as_deref() == Some(path.as_str())),
                busy: self.busy.get(path).copied(),
                failure: self.failures.get(path).copied(),
            })
            .collect();

        NetworkState {
            networking: self.manager.networking_enabled.unwrap_or(false),
            wifi,
            connectivity: self.manager.connectivity,
            metered: self.manager.metered,
            primary: self.manager.primary.clone(),
            adapters: self
                .adapters()
                .map(|(path, record)| Adapter {
                    id: NetworkId::new(path.clone()),
                    interface: record.properties.interface.clone().unwrap_or_default(),
                    usb: record.properties.usb,
                    hotspot: record.wireless.hotspot,
                })
                .collect(),
            adapter: self
                .wireless_device()
                .map(|(path, _)| NetworkId::new(path.clone())),
            hotspot: self.hotspot(),
            sign_in: self.sign_in(),
            networks,
            known,
            wired,
            vpn,
            scanning: self.scan.is_some(),
        }
    }

    fn device_of(&self, profile: &str) -> Option<String> {
        let mut actives = self.actives.values();
        let active = actives.find(|active| active.connection.as_deref() == Some(profile))?;
        active.devices.first().cloned()
    }

    fn attempted(&self, device: &str) -> Option<String> {
        let current = self.devices.get(device)?.properties.active.as_ref();
        let current = current.and_then(|path| self.actives.get(path));
        let mut others = self.actives.values();
        current
            .or_else(|| others.find(|active| active.devices.iter().any(|one| one == device)))?
            .connection
            .clone()
    }

    fn address_at(&self, config: Option<&str>) -> Option<String> {
        self.ip4.get(config?)?.addresses.first().cloned()
    }

    fn address_of(&self, device: &str) -> Option<String> {
        self.address_at(self.devices.get(device)?.properties.ip4.as_deref())
    }

    fn profile_of(&self, id: &NetworkId) -> Option<String> {
        let key = id.as_str();
        if self.profiles.contains_key(key) {
            return Some(key.to_owned());
        }
        let point = self.access_points.get(key)?;
        self.saved_at(key, point).map(|one| one.as_str().to_owned())
    }

    fn saved_at(&self, path: &str, point: &nm::AccessPointProperties) -> Option<NetworkId> {
        let running = self
            .wireless_device()
            .filter(|(_, record)| record.wireless.active_access_point.as_deref() == Some(path))
            .and_then(|(device, _)| self.attempted(device));
        self.usable_profiles()
            .find(|(path, profile)| Some(*path) == running.as_ref() && profile.ssid == point.ssid)
            .map(|(path, _)| NetworkId::new(path.clone()))
            .or_else(|| self.profile_matching(point.ssid.as_deref(), Some(point)))
    }

    fn profile_matching(
        &self,
        ssid: Option<&str>,
        point: Option<&nm::AccessPointProperties>,
    ) -> Option<NetworkId> {
        let ssid = ssid?;
        self.usable_profiles()
            .filter(|(_, profile)| profile.ssid.as_deref() == Some(ssid))
            .filter(|(_, profile)| point.is_none_or(|point| call::fits(profile, point)))
            .max_by_key(|(path, profile)| {
                (
                    point.is_some_and(|point| {
                        point
                            .bssid
                            .as_deref()
                            .is_some_and(|bssid| profile.seen_bssids.iter().any(|one| one == bssid))
                    }),
                    profile.timestamp,
                    std::cmp::Reverse((*path).clone()),
                )
            })
            .map(|(path, _)| NetworkId::new(path.clone()))
    }

    fn publish(&self) {
        if !self.adopted {
            return;
        }
        self.state.set(self.build());
    }

    fn bus(ctx: &Ctx<Self>) -> Result<zbus::Connection, NetworkError> {
        ctx.system_bus()
            .cloned()
            .map_err(|reason| NetworkError::Unavailable(reason.to_owned()))
    }

    fn mark(&mut self, key: &str, busy: Busy) {
        self.busy.insert(key.to_owned(), busy);
    }

    fn dispatch<T, F, Fut>(
        &mut self,
        ctx: &Ctx<Self>,
        key: Option<String>,
        reply: Reply<T>,
        work: F,
    ) where
        T: Send + 'static,
        F: FnOnce(zbus::Connection) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<T, NetworkError>> + Send + 'static,
    {
        let connection = match Self::bus(ctx) {
            Ok(connection) => connection,
            Err(error) => {
                let _ = reply.send(Err(error));
                return;
            }
        };
        ctx.spawn_detached(move |ctx| async move {
            let outcome = work(connection).await;
            if let Some(key) = key {
                let _ = ctx
                    .events()
                    .send(Input::Event(Event::Settled { key }))
                    .await;
            }
            let _ = reply.send(outcome);
        });
    }

    async fn run(&mut self, ctx: &Ctx<Self>, command: Command) {
        match command {
            Command::Follow { id, reply } => {
                let known = self.adapters().any(|(path, _)| path == id.as_str());
                if known {
                    self.followed = Some(id.0);
                    self.publish();
                }
                let refused = NetworkError::Failed(Failure::NoDevice);
                let _ = reply.send(known.then_some(()).ok_or(refused));
            }
            Command::SetNetworkingEnabled { enabled, reply } => {
                self.dispatch(ctx, None, reply, move |connection| async move {
                    settle(
                        Action::Radio,
                        call::set_networking(&connection, enabled).await,
                    )
                });
            }
            Command::SetWifiEnabled { enabled, reply } => {
                self.dispatch(ctx, None, reply, move |connection| async move {
                    settle(Action::Radio, call::set_wifi(&connection, enabled).await)
                });
            }
            Command::ConnectAccessPoint { id, reply } => {
                let Some(device) = self.wireless_device().map(|(path, _)| path.clone()) else {
                    let _ = reply.send(Err(NetworkError::Failed(Failure::NoDevice)));
                    return;
                };
                let Some(point) = self.access_points.get(id.as_str()).cloned() else {
                    let _ = reply.send(Err(NetworkError::Failed(Failure::NotFound)));
                    return;
                };
                let saved = self
                    .profile_matching(point.ssid.as_deref(), Some(&point))
                    .map(|one| one.as_str().to_owned());
                if saved.is_none() && !call::joinable(point.security()) {
                    let _ = reply.send(Err(NetworkError::Failed(Failure::ConfigFailed)));
                    return;
                }
                let specific = id.as_str().to_owned();
                if let Some(saved) = &saved {
                    self.failures.remove(saved);
                }
                self.mark(id.as_str(), Busy::Connecting);
                self.publish();
                let raw = point.raw_ssid.clone();
                let security = point.security();
                let key = id.as_str().to_owned();
                self.dispatch(ctx, Some(key), reply, move |connection| async move {
                    let outcome = match saved {
                        Some(saved) => {
                            call::activate(&connection, &saved, &device, &specific).await
                        }
                        None => {
                            call::add_and_activate(
                                &connection,
                                &raw,
                                security,
                                false,
                                &device,
                                &specific,
                            )
                            .await
                        }
                    };
                    settle(Action::Connect, outcome)
                });
            }
            Command::ConnectHidden {
                ssid,
                security,
                reply,
            } => {
                let Some(device) = self.wireless_device().map(|(path, _)| path.clone()) else {
                    let _ = reply.send(Err(NetworkError::Failed(Failure::NoDevice)));
                    return;
                };
                let raw = ssid.into_bytes();
                self.dispatch(ctx, None, reply, move |connection| async move {
                    settle(
                        Action::Hidden,
                        call::add_and_activate(&connection, &raw, security, true, &device, "/")
                            .await,
                    )
                });
            }
            Command::ConnectProfile { id, reply } => {
                let device = self
                    .wireless_device()
                    .map(|(path, _)| path.clone())
                    .unwrap_or_else(|| "/".to_owned());
                let saved = id.as_str().to_owned();
                self.failures.remove(&saved);
                self.mark(id.as_str(), Busy::Connecting);
                self.publish();
                let key = id.as_str().to_owned();
                self.dispatch(ctx, Some(key), reply, move |connection| async move {
                    settle(
                        Action::Connect,
                        call::activate(&connection, &saved, &device, "/").await,
                    )
                });
            }
            Command::ConnectDevice { id, reply } => {
                if !self.devices.contains_key(id.as_str()) {
                    let _ = reply.send(Err(NetworkError::Failed(Failure::NotFound)));
                    return;
                }
                let device = id.as_str().to_owned();
                self.mark(id.as_str(), Busy::Connecting);
                self.publish();
                let key = id.as_str().to_owned();
                self.dispatch(ctx, Some(key), reply, move |connection| async move {
                    settle(
                        Action::Connect,
                        call::activate_device(&connection, &device).await,
                    )
                });
            }
            Command::Disconnect { id, reply } => {
                let Some(active) = self.active_for(&id) else {
                    let _ = reply.send(Ok(()));
                    return;
                };
                self.mark(id.as_str(), Busy::Disconnecting);
                self.publish();
                let key = id.as_str().to_owned();
                self.dispatch(ctx, Some(key), reply, move |connection| async move {
                    settle(
                        Action::Disconnect,
                        call::deactivate(&connection, &active).await,
                    )
                });
            }
            Command::Forget { id, reply } => {
                let Some(saved) = self.profile_of(&id) else {
                    let _ = reply.send(Err(NetworkError::Failed(Failure::NotFound)));
                    return;
                };
                self.mark(&saved, Busy::Forgetting);
                self.publish();
                let key = saved.clone();
                self.dispatch(ctx, Some(key), reply, move |connection| async move {
                    settle(Action::Forget, call::forget(&connection, &saved).await)
                });
            }
            Command::Options { id, reply } => {
                let Some(saved) = self.profile_of(&id) else {
                    let _ = reply.send(Err(NetworkError::Failed(Failure::Removed)));
                    return;
                };
                self.dispatch(ctx, None, reply, move |connection| async move {
                    taken(Action::Edit, call::options(&connection, &saved).await)
                });
            }
            Command::Edit { id, change, reply } => {
                let Some(saved) = self.profile_of(&id) else {
                    let _ = reply.send(Err(NetworkError::Failed(Failure::Removed)));
                    return;
                };
                let device = self.device_of(&saved);
                self.dispatch(ctx, None, reply, move |connection| async move {
                    let edited = call::edit(&connection, &saved, device.as_deref(), &change);
                    settle(Action::Edit, edited.await)
                });
            }
            Command::Share { id, reply } => {
                let Some(saved) = self.profile_of(&id) else {
                    let _ = reply.send(Err(NetworkError::Failed(Failure::Removed)));
                    return;
                };
                self.dispatch(ctx, None, reply, move |connection| async move {
                    taken(Action::Edit, call::share(&connection, &saved).await)?
                        .ok_or(NetworkError::Failed(Failure::NeedSecrets))
                });
            }
            Command::StartHotspot {
                name,
                password,
                reply,
            } => {
                let Some(device) = self.wireless_device().map(|(path, _)| path.clone()) else {
                    let _ = reply.send(Err(NetworkError::Failed(Failure::NoDevice)));
                    return;
                };
                let saved = self.hotspot().map(|hotspot| hotspot.profile.0);
                if let Some(saved) = &saved {
                    self.failures.remove(saved);
                }
                self.dispatch(ctx, None, reply, move |connection| async move {
                    let saved = saved.as_deref();
                    let started =
                        call::start_hotspot(&connection, saved, &device, &name, &password);
                    settle(Action::Hotspot, started.await)
                });
            }
            Command::StartScan { reply } => {
                let Some(device) = self
                    .wireless_usable()
                    .then(|| self.wireless_device().map(|(path, _)| path.clone()))
                    .flatten()
                else {
                    let _ = reply.send(Err(NetworkError::Failed(Failure::NoDevice)));
                    return;
                };
                self.scans = self.scans.wrapping_add(1);
                self.scan = Some(self.scans);
                self.deadline = self.config.scan_timeout.and_then(|timeout| {
                    chrono::Utc::now().checked_add_signed(
                        chrono::TimeDelta::from_std(timeout).unwrap_or_default(),
                    )
                });
                self.publish();
                self.dispatch(ctx, None, reply, move |connection| async move {
                    settle(Action::Scan, call::scan(&connection, &device).await)
                });
            }
            Command::StopScan { reply } => {
                self.scan = None;
                self.deadline = None;
                self.publish();
                let _ = reply.send(Ok(()));
            }
            Command::ConnectVpn { id, reply } => {
                let saved = id.as_str().to_owned();
                self.failures.remove(&saved);
                self.mark(id.as_str(), Busy::Connecting);
                self.publish();
                let key = id.as_str().to_owned();
                self.dispatch(ctx, Some(key), reply, move |connection| async move {
                    settle(
                        Action::Connect,
                        call::activate_vpn(&connection, &saved).await,
                    )
                });
            }
            Command::DisconnectVpn { id, reply } => {
                let Some(active) = self.active_for(&id) else {
                    let _ = reply.send(Ok(()));
                    return;
                };
                self.mark(id.as_str(), Busy::Disconnecting);
                self.publish();
                let key = id.as_str().to_owned();
                self.dispatch(ctx, Some(key), reply, move |connection| async move {
                    settle(
                        Action::Disconnect,
                        call::deactivate(&connection, &active).await,
                    )
                });
            }
        }
    }

    fn halt(&mut self) {
        self.scan = None;
        self.deadline = None;
        self.publish();
    }

    fn active_for(&self, id: &NetworkId) -> Option<String> {
        self.actives
            .iter()
            .find(|(_, active)| {
                active.connection.as_deref() == Some(id.as_str())
                    || active.specific_object.as_deref() == Some(id.as_str())
                    || active.devices.iter().any(|device| device == id.as_str())
            })
            .map(|(path, _)| path.clone())
    }
}

#[cfg(test)]
mod tests;
