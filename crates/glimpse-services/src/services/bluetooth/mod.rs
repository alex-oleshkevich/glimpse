mod call;
mod failure;
mod source;

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use tokio::sync::oneshot;
use zbus::zvariant::OwnedValue;

use glimpse_dbus::bluez::{
    self, AdapterProperties, Codec, DeviceIcon, DeviceProperties, DisconnectReason, Power, Profile,
    TransportProperties,
};

pub use failure::Failure;
use failure::{Action, classify};

use crate::{
    context::Ctx,
    publisher::Publisher,
    service::{CommandError, Input, Service},
    subscription::Sub,
};

pub(crate) type Properties = HashMap<String, OwnedValue>;
pub(crate) type Interfaces = HashMap<String, Properties>;
pub(crate) type Objects = BTreeMap<String, Interfaces>;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(String);

impl DeviceId {
    pub fn new(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdapterId(String);

impl AdapterId {
    pub fn new(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    pub id: AdapterId,
    pub alias: String,
    pub power: Power,
    pub discoverable: bool,
    pub visible_for: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    Connecting,
    Disconnecting,
    Pairing,
    Forgetting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    pub address: String,
    pub name: String,
    pub icon: DeviceIcon,
    pub paired: bool,
    pub bonded: bool,
    pub trusted: bool,
    pub blocked: bool,
    pub connected: bool,
    pub battery: Option<u8>,
    pub codec: Option<Codec>,
    pub rssi: Option<i16>,
    pub profiles: Vec<Profile>,
    pub busy: Option<Busy>,
    pub failure: Option<Failure>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirmation {
    Forget { device: DeviceId, connected: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Timed,
    Held,
}

const ACTIVE: &str = "bluetooth-active-symbolic";
const IDLE: &str = "bluetooth-symbolic";
const SCANNING: &str = "bluetooth-acquiring-symbolic";
const OFF: &str = "bluetooth-disabled-symbolic";
const BLOCKED: &str = "bluetooth-hardware-disabled-symbolic";

pub fn icon_for(power: Power, discovering: bool, any_connected: bool) -> &'static str {
    match power {
        Power::Blocked => BLOCKED,
        Power::Off | Power::Disabling => OFF,
        Power::Enabling => IDLE,
        Power::On if discovering => SCANNING,
        Power::On if any_connected => ACTIVE,
        Power::On => IDLE,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BluetoothState {
    pub adapters: Vec<Adapter>,
    pub adapter: Option<Adapter>,
    pub devices: Vec<Device>,
    pub scan: Option<Hold>,
    pub confirm: Option<Confirmation>,
}

impl BluetoothState {
    pub fn scanning(&self) -> bool {
        self.scan.is_some()
    }

    pub fn held(&self) -> bool {
        self.scan == Some(Hold::Held)
    }

    pub fn icon_name(&self) -> Option<&'static str> {
        let adapter = self.adapter.as_ref()?;
        Some(icon_for(
            adapter.power,
            self.held(),
            self.connected().next().is_some(),
        ))
    }
}

impl Device {
    pub fn known(&self) -> bool {
        self.paired || self.bonded || self.connected || self.trusted
    }
}

impl BluetoothState {
    pub fn device(&self, id: &DeviceId) -> Option<&Device> {
        self.devices.iter().find(|device| &device.id == id)
    }

    pub fn name(&self, id: &DeviceId) -> Option<&str> {
        self.device(id).map(|device| device.name.as_str())
    }

    pub fn connected(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(|device| device.connected)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    scan_timeout: Option<Duration>,
    hide_unnamed: bool,
}

impl From<&glimpse_config::Config> for Config {
    fn from(document: &glimpse_config::Config) -> Self {
        Self {
            scan_timeout: (document.bluetooth.scan_timeout > 0)
                .then(|| Duration::from_secs(document.bluetooth.scan_timeout)),
            hide_unnamed: document.bluetooth.hide_unnamed,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub enum Watch {
    NameOwner,
    Objects(u64),
    Properties(u64),
    Disconnects(u64),
    Scan(u64),
    ScanDeadline(u64),
}

type Reply = oneshot::Sender<Result<(), BluetoothError>>;

#[derive(Debug, thiserror::Error)]
pub enum BluetoothError {
    #[error("bluetooth refused the command: {0:?}")]
    Failed(Failure),
    #[error(transparent)]
    Service(#[from] CommandError),
}

impl BluetoothError {
    pub fn failure(&self) -> Option<Failure> {
        match self {
            Self::Failed(failure) => Some(*failure),
            Self::Service(_) => None,
        }
    }
}

pub enum Command {
    Follow {
        id: AdapterId,
        reply: Reply,
    },
    SetName {
        name: String,
        reply: Reply,
    },
    SetPowered {
        powered: bool,
        reply: Reply,
    },
    SetDiscoverable {
        on: bool,
        reply: Reply,
    },
    StartScan {
        hold: Hold,
        reply: Reply,
    },
    StopScan {
        reply: Reply,
    },
    Connect {
        id: DeviceId,
        reply: Reply,
    },
    Disconnect {
        id: DeviceId,
        reply: Reply,
    },
    Pair {
        id: DeviceId,
        reply: Reply,
    },
    SetTrusted {
        id: DeviceId,
        trusted: bool,
        reply: Reply,
    },
    Rename {
        id: DeviceId,
        name: String,
        reply: Reply,
    },
    Forget {
        id: DeviceId,
        confirmed: bool,
        reply: Reply,
    },
    DismissConfirmation {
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
    Settled {
        id: DeviceId,
        busy: Busy,
        failure: Option<Failure>,
    },
    Disconnected {
        path: String,
        reason: DisconnectReason,
    },
    Scanning {
        generation: u64,
        outcome: Result<(), Failure>,
    },
    ScanExpired(u64),
    Unavailable(String),
}

#[derive(Debug, Default)]
struct Record {
    properties: DeviceProperties,
    battery: Option<u8>,
    busy: Option<Busy>,
    failure: Option<Failure>,
}

#[derive(Debug)]
struct Scan {
    adapter: String,
    hold: Hold,
    generation: u64,
    asked: Option<Vec<Reply>>,
}

pub struct Bluetooth {
    state: Publisher<BluetoothState>,
    config: Config,
    generation: u64,
    adopted: bool,
    followed: Option<AdapterId>,
    scan: Option<Scan>,
    scans: u64,
    deadline: Option<chrono::DateTime<chrono::Utc>>,
    confirm: Option<Confirmation>,
    adapters: BTreeMap<String, AdapterProperties>,
    devices: BTreeMap<String, Record>,
    transports: BTreeMap<String, TransportProperties>,
}

pub type BluetoothHandle = crate::ServiceEndpoint<Bluetooth>;

impl crate::ServiceEndpoint<Bluetooth> {
    pub async fn follow(&self, id: AdapterId) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::Follow { id, reply }
        })
        .await?
    }

    pub async fn set_name(&self, name: String) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::SetName { name, reply }
        })
        .await?
    }

    pub async fn rename(&self, id: DeviceId, name: String) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::Rename { id, name, reply }
        })
        .await?
    }

    pub async fn set_powered(&self, powered: bool) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::SetPowered { powered, reply }
        })
        .await?
    }

    pub async fn start_scan(&self, hold: Hold) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::StartScan { hold, reply }
        })
        .await?
    }

    pub async fn set_discoverable(&self, on: bool) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::SetDiscoverable { on, reply }
        })
        .await?
    }

    pub async fn stop_scan(&self) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::StopScan { reply }
        })
        .await?
    }

    pub async fn connect(&self, id: DeviceId) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::Connect { id, reply }
        })
        .await?
    }

    pub async fn disconnect(&self, id: DeviceId) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::Disconnect { id, reply }
        })
        .await?
    }

    pub async fn pair(&self, id: DeviceId) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::Pair { id, reply }
        })
        .await?
    }

    pub async fn set_trusted(&self, id: DeviceId, trusted: bool) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::SetTrusted { id, trusted, reply }
        })
        .await?
    }

    pub async fn forget(&self, id: DeviceId, confirmed: bool) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::Forget {
                id,
                confirmed,
                reply,
            }
        })
        .await?
    }

    pub async fn dismiss_confirmation(&self) -> Result<(), BluetoothError> {
        self.call("bluetooth stopped before completing the command", |reply| {
            Command::DismissConfirmation { reply }
        })
        .await?
    }
}

fn settle(action: Action, outcome: zbus::Result<()>) -> Result<(), Failure> {
    let Err(error) = outcome else {
        return Ok(());
    };
    let settled = classify(action, &error);
    if let Err(failure) = settled {
        let (name, detail) = match &error {
            zbus::Error::MethodError(name, detail, _) => {
                (name.as_str(), detail.as_deref().unwrap_or_default())
            }
            _ => ("", ""),
        };
        tracing::warn!(
            ?action,
            ?failure,
            name,
            detail,
            "bluetooth refused a command"
        );
    }
    settled
}

impl Service for Bluetooth {
    const NAME: &'static str = "bluetooth";
    type Config = Config;
    type State = BluetoothState;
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
            Sub::stream(Watch::Properties(self.generation), source::properties),
            Sub::stream(Watch::Disconnects(self.generation), source::disconnects),
        ];
        if let Some(scan) = &self.scan {
            let (adapter, generation) = (scan.adapter.clone(), scan.generation);
            subs.push(Sub::stream(Watch::Scan(generation), move |_| {
                source::scan(adapter, generation)
            }));
        }
        if let Some(at) = self.deadline {
            subs.push(Sub::deadline(
                Watch::ScanDeadline(self.scans),
                at,
                Event::ScanExpired(self.scans),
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
            scan: None,
            scans: 0,
            deadline: None,
            confirm: None,
            adapters: BTreeMap::new(),
            devices: BTreeMap::new(),
            transports: BTreeMap::new(),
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
                self.adopt(*objects);
                ctx.running();
                self.settle_scan();
                self.publish();
            }
            Input::Event(Event::OwnerMissed) => {
                self.generation = self.generation.wrapping_add(1);
                self.adopted = false;
            }
            Input::Event(Event::NameOwner(owner)) => match owner {
                Some(_) => {
                    self.generation = self.generation.wrapping_add(1);
                    self.adopted = false;
                    self.end_scan();
                    self.publish();
                }
                None => {
                    self.confirm = None;
                    self.end_scan();
                    self.adapters.clear();
                    self.devices.clear();
                    self.transports.clear();
                    self.publish();
                    ctx.degraded("org.bluez left the bus");
                }
            },
            Input::Event(Event::InterfacesAdded { path, interfaces }) if self.adopted => {
                self.add(&path, interfaces);
                self.settle_scan();
                self.publish();
            }
            Input::Event(Event::InterfacesRemoved { path, interfaces }) if self.adopted => {
                self.remove(&path, &interfaces);
                self.settle_scan();
                self.publish();
            }
            Input::Event(Event::PropertiesChanged {
                path,
                interface,
                changed,
                invalidated,
            }) if self.adopted => {
                self.change(&path, &interface, &changed);
                self.invalidate(&path, &interface, &invalidated);
                self.settle_scan();
                self.publish();
            }
            Input::Event(Event::Settled { id, busy, failure }) => {
                let mut answered = false;
                if let Some(record) = self.devices.get_mut(id.as_str())
                    && record.busy == Some(busy)
                {
                    record.busy = None;
                    record.failure = failure;
                    answered = true;
                }
                if answered && busy == Busy::Pairing && failure.is_none() {
                    self.trust_then_connect(ctx, &id);
                }
                self.publish();
            }
            Input::Event(Event::Disconnected { path, reason }) => {
                if let Some(record) = self.devices.get_mut(&path) {
                    record.failure = failure::dropped(reason);
                }
                self.publish();
            }
            Input::Event(Event::Scanning {
                generation,
                outcome,
            }) => {
                let scan = self.scan.as_mut();
                let Some(scan) = scan.filter(|scan| scan.generation == generation) else {
                    return;
                };
                for reply in scan.asked.take().into_iter().flatten() {
                    let _ = reply.send(outcome.map_err(BluetoothError::Failed));
                }
                if outcome.is_err() {
                    self.end_scan();
                    self.publish();
                }
            }
            Input::Event(Event::ScanExpired(generation)) => {
                if self.scans == generation {
                    self.end_scan();
                    self.publish();
                }
            }
            Input::Event(Event::Unavailable(reason)) => ctx.degraded(reason),
            Input::Event(
                Event::InterfacesAdded { .. }
                | Event::InterfacesRemoved { .. }
                | Event::PropertiesChanged { .. },
            ) => {}
        }
    }
}

impl Bluetooth {
    async fn run(&mut self, ctx: &Ctx<Self>, command: Command) {
        match command {
            Command::DismissConfirmation { reply } => {
                self.confirm = None;
                self.publish();
                let _ = reply.send(Ok(()));
            }
            Command::StopScan { reply } => {
                self.end_scan();
                self.publish();
                let _ = reply.send(Ok(()));
            }
            Command::Follow { id, reply } => {
                if !self.adapters.contains_key(id.as_str()) {
                    let unknown = "there is no such bluetooth adapter".to_owned();
                    let _ = reply.send(Err(CommandError::InvalidArgument(unknown).into()));
                    return;
                }
                self.followed = Some(id);
                self.settle_scan();
                self.publish();
                let _ = reply.send(Ok(()));
            }
            Command::Forget {
                id,
                confirmed: false,
                reply,
            } => {
                let connected = self
                    .devices
                    .get(id.as_str())
                    .is_some_and(|record| record.properties.connected == Some(true));
                self.confirm = Some(Confirmation::Forget {
                    device: id,
                    connected,
                });
                self.publish();
                let _ = reply.send(Ok(()));
            }
            command => {
                if matches!(command, Command::Forget { .. } | Command::SetTrusted { .. }) {
                    self.settled();
                }
                self.dispatch(ctx, command).await;
            }
        }
    }

    async fn dispatch(&mut self, ctx: &Ctx<Self>, command: Command) {
        let connection = match ctx.system_bus() {
            Ok(connection) => connection.clone(),
            Err(reason) => return reject(command, reason),
        };
        let Some(adapter) = self.adapter().map(|(path, _)| path.clone()) else {
            return reject(command, "there is no bluetooth adapter");
        };

        match command {
            Command::SetPowered { powered, reply } => {
                detached(ctx, Action::Power, reply, async move {
                    call::set_powered(&connection, &adapter, powered).await
                });
            }
            Command::SetDiscoverable { on, reply } => {
                detached(ctx, Action::Discoverable, reply, async move {
                    call::set_discoverable(&connection, &adapter, on).await
                });
            }
            Command::SetName { name, reply } => {
                detached(ctx, Action::Rename, reply, async move {
                    call::set_name(&connection, &adapter, &name).await
                });
            }
            Command::Rename { id, name, reply } => {
                detached(ctx, Action::Rename, reply, async move {
                    call::rename(&connection, id.as_str(), &name).await
                });
            }
            Command::StartScan { hold, reply } => {
                self.begin_scan(adapter, hold, reply);
                self.publish();
            }
            Command::SetTrusted {
                id, trusted, reply, ..
            } => {
                let path = id.as_str().to_owned();
                detached(ctx, Action::Trust, reply, async move {
                    call::set_trusted(&connection, &path, trusted).await
                });
            }
            Command::Connect { id, reply } => {
                let path = id.as_str().to_owned();
                self.spawned(
                    ctx,
                    id,
                    Busy::Connecting,
                    Action::Connect,
                    reply,
                    async move { call::connect(&connection, &path).await },
                );
            }
            Command::Disconnect { id, reply } => {
                let path = id.as_str().to_owned();
                self.spawned(
                    ctx,
                    id,
                    Busy::Disconnecting,
                    Action::Disconnect,
                    reply,
                    async move { call::disconnect(&connection, &path).await },
                );
            }
            Command::Pair { id, reply } => {
                let path = id.as_str().to_owned();
                self.spawned(ctx, id, Busy::Pairing, Action::Pair, reply, async move {
                    call::pair(&connection, &path).await
                });
            }
            Command::Forget { id, reply, .. } => {
                let path = id.as_str().to_owned();
                self.spawned(
                    ctx,
                    id,
                    Busy::Forgetting,
                    Action::Forget,
                    reply,
                    async move { call::forget(&connection, &path).await },
                );
            }
            Command::DismissConfirmation { reply }
            | Command::StopScan { reply }
            | Command::Follow { reply, .. } => {
                let _ = reply.send(Err(CommandError::Internal(
                    "that command is answered locally and never reaches the bus".to_owned(),
                )
                .into()));
            }
        }
    }

    fn spawned(
        &mut self,
        ctx: &Ctx<Self>,
        id: DeviceId,
        busy: Busy,
        action: Action,
        reply: Reply,
        work: impl Future<Output = zbus::Result<()>> + Send + 'static,
    ) {
        let Some(record) = self.devices.get_mut(id.as_str()) else {
            let _ = reply.send(Err(CommandError::InvalidArgument(
                "there is no such device".to_owned(),
            )
            .into()));
            return;
        };
        if record.busy.is_some() {
            let _ = reply.send(Err(CommandError::Unavailable(
                "that device is already busy".to_owned(),
            )
            .into()));
            return;
        }
        record.busy = Some(busy);
        self.publish();

        ctx.spawn_detached(move |ctx| async move {
            let outcome = settle(action, work.await);
            let _ = ctx
                .events()
                .send(Input::Event(Event::Settled {
                    id,
                    busy,
                    failure: outcome.err(),
                }))
                .await;
            let _ = reply.send(outcome.map_err(BluetoothError::Failed));
        });
    }

    fn settled(&mut self) {
        if self.confirm.take().is_some() {
            self.publish();
        }
    }

    fn trust_then_connect(&self, ctx: &Ctx<Self>, id: &DeviceId) {
        let Ok(connection) = ctx.system_bus().cloned() else {
            return;
        };
        let path = id.as_str().to_owned();
        let device = id.clone();
        let events = ctx.events();
        ctx.spawn_detached(move |_ctx| async move {
            if let Err(error) = call::set_trusted(&connection, &path, true).await {
                tracing::warn!(%error, device = %path, "paired but not trusted; it will not reconnect on its own");
            }

            let (reply, outcome) = oneshot::channel();
            let connect = Command::Connect {
                id: device.clone(),
                reply,
            };
            if events.send(Input::Command(connect)).await.is_err() {
                return;
            }
            if let Ok(Err(error)) = outcome.await {
                tracing::warn!(
                    %error,
                    device = %device.as_str(),
                    "paired but could not connect; the device row carries the reason"
                );
            }
        });
    }

    fn begin_scan(&mut self, adapter: String, hold: Hold, reply: Reply) {
        self.scans = self.scans.wrapping_add(1);
        self.deadline = match hold {
            Hold::Held => None,
            Hold::Timed => self.config.scan_timeout.and_then(|timeout| {
                let timeout = chrono::TimeDelta::from_std(timeout).ok()?;
                chrono::Utc::now().checked_add_signed(timeout)
            }),
        };
        let Some(scan) = &mut self.scan else {
            self.scan = Some(Scan {
                adapter,
                hold,
                generation: self.scans,
                asked: Some(vec![reply]),
            });
            return;
        };
        scan.hold = hold;
        match &mut scan.asked {
            Some(asked) => asked.push(reply),
            None => drop(reply.send(Ok(()))),
        }
    }

    fn end_scan(&mut self) {
        self.deadline = None;
        let asked = self.scan.take().and_then(|scan| scan.asked);
        for reply in asked.into_iter().flatten() {
            let ended = "the scan ended before bluez answered".to_owned();
            let _ = reply.send(Err(CommandError::Unavailable(ended).into()));
        }
    }

    fn settle_scan(&mut self) {
        let on = self
            .adapter()
            .filter(|(_, properties)| power(properties).is_on())
            .map(|(path, _)| path);
        if self
            .scan
            .as_ref()
            .is_some_and(|scan| Some(&scan.adapter) != on)
        {
            self.end_scan();
        }
    }

    fn adapter(&self) -> Option<(&String, &AdapterProperties)> {
        let followed = self.followed.as_ref();
        followed
            .and_then(|id| self.adapters.get_key_value(id.as_str()))
            .or_else(|| self.adapters.first_key_value())
    }

    fn adopt(&mut self, objects: Objects) {
        self.adapters.clear();
        self.devices.clear();
        self.transports.clear();
        for (path, interfaces) in objects {
            self.add(&path, interfaces);
        }
    }

    fn add(&mut self, path: &str, interfaces: Interfaces) {
        for (interface, properties) in interfaces {
            self.change(path, &interface, &properties);
        }
    }

    fn change(&mut self, path: &str, interface: &str, properties: &Properties) {
        match interface {
            bluez::ADAPTER1 => {
                let held = self.adapters.entry(path.to_owned()).or_default();
                merge_adapter(held, bluez::decode_adapter(properties));
            }
            bluez::DEVICE1 => {
                let decoded = bluez::decode_device(properties);
                let connected = decoded.connected == Some(true);
                let held = self.devices.entry(path.to_owned()).or_default();
                merge_device(&mut held.properties, decoded);
                if connected {
                    held.failure = None;
                }
            }
            bluez::BATTERY1 => {
                let held = self.devices.entry(path.to_owned()).or_default();
                let decoded = bluez::decode_battery(properties);
                if decoded.percentage.is_some() {
                    held.battery = decoded.percentage;
                }
            }
            bluez::MEDIA_TRANSPORT1 => {
                let held = self.transports.entry(path.to_owned()).or_default();
                merge_transport(held, bluez::decode_transport(properties));
            }
            _ => {}
        }
    }

    fn invalidate(&mut self, path: &str, interface: &str, names: &[String]) {
        if interface != bluez::DEVICE1 {
            return;
        }
        let Some(held) = self.devices.get_mut(path) else {
            return;
        };
        for name in names {
            match name.as_str() {
                "RSSI" => held.properties.rssi = None,
                "Icon" => held.properties.icon = None,
                "Class" => held.properties.class = None,
                "UUIDs" => held.properties.uuids = None,
                _ => {}
            }
        }
    }

    fn remove(&mut self, path: &str, interfaces: &[String]) {
        for interface in interfaces {
            match interface.as_str() {
                bluez::ADAPTER1 => {
                    self.adapters.remove(path);
                }
                bluez::DEVICE1 => {
                    self.devices.remove(path);
                }
                bluez::BATTERY1 => {
                    if let Some(held) = self.devices.get_mut(path) {
                        held.battery = None;
                    }
                }
                bluez::MEDIA_TRANSPORT1 => {
                    self.transports.remove(path);
                }
                _ => {}
            }
        }
    }

    fn publish(&mut self) {
        let confirm = self.confirm.clone();

        let Some((followed, _)) = self.adapter() else {
            self.state.set(BluetoothState {
                confirm,
                ..Default::default()
            });
            return;
        };

        let adapters: Vec<Adapter> = self
            .adapters
            .iter()
            .map(|(path, properties)| Adapter {
                id: AdapterId::new(path),
                alias: properties.alias.clone().unwrap_or_default(),
                power: power(properties),
                discoverable: properties.discoverable.unwrap_or_default(),
                visible_for: properties
                    .discoverable_timeout
                    .filter(|seconds| *seconds > 0)
                    .map(|seconds| Duration::from_secs(seconds.into())),
            })
            .collect();
        let adapter = adapters
            .iter()
            .find(|adapter| adapter.id.as_str() == followed)
            .cloned();

        let mut devices: Vec<Device> = self
            .devices
            .iter()
            .filter(|(path, _)| is_device_path(followed, path))
            .map(|(path, record)| self.project(path, record))
            .filter(|device| {
                !self.config.hide_unnamed
                    || device.known()
                    || !bluez::is_synthesized_name(&device.name, &device.address)
            })
            .collect();
        devices.sort_by(order);

        self.state.set(BluetoothState {
            adapters,
            adapter,
            devices,
            scan: self.scan.as_ref().map(|scan| scan.hold),
            confirm,
        });
    }

    fn project(&self, path: &str, record: &Record) -> Device {
        let properties = &record.properties;
        let address = properties.address.clone().unwrap_or_default();
        let name = properties.alias.clone().unwrap_or_else(|| address.clone());
        let connected = properties.connected.unwrap_or_default();

        Device {
            id: DeviceId(path.to_owned()),
            address,
            name,
            icon: bluez::device_icon(properties.icon.as_deref(), properties.class),
            paired: properties.paired.unwrap_or_default(),
            bonded: properties.bonded.unwrap_or_default(),
            trusted: properties.trusted.unwrap_or_default(),
            blocked: properties.blocked.unwrap_or_default(),
            connected,
            battery: record.battery,
            codec: connected.then(|| self.codec(path)).flatten(),
            rssi: properties.rssi,
            profiles: bluez::profiles(properties.uuids.as_deref().unwrap_or_default()),
            busy: record.busy,
            failure: record.failure,
        }
    }

    fn codec(&self, path: &str) -> Option<Codec> {
        let transport = self
            .transports
            .values()
            .find(|transport| transport.device.as_deref() == Some(path))?;

        Some(bluez::codec(
            transport.codec?,
            transport.configuration.as_deref(),
        ))
    }
}

fn detached(
    ctx: &Ctx<Bluetooth>,
    action: Action,
    reply: Reply,
    work: impl Future<Output = zbus::Result<()>> + Send + 'static,
) {
    ctx.spawn_detached(move |_ctx| async move {
        let _ = reply.send(settle(action, work.await).map_err(BluetoothError::Failed));
    });
}

fn reject(command: Command, reason: &str) {
    let refused: Result<(), BluetoothError> =
        Err(CommandError::Unavailable(reason.to_owned()).into());
    match command {
        Command::Follow { reply, .. }
        | Command::SetName { reply, .. }
        | Command::Rename { reply, .. }
        | Command::SetPowered { reply, .. }
        | Command::SetDiscoverable { reply, .. }
        | Command::StartScan { reply, .. }
        | Command::StopScan { reply }
        | Command::Connect { reply, .. }
        | Command::Disconnect { reply, .. }
        | Command::Pair { reply, .. }
        | Command::SetTrusted { reply, .. }
        | Command::Forget { reply, .. }
        | Command::DismissConfirmation { reply } => {
            let _ = reply.send(refused);
        }
    }
}

fn power(properties: &AdapterProperties) -> Power {
    properties
        .power_state
        .unwrap_or_else(|| Power::from_powered(properties.powered.unwrap_or_default()))
}

fn order(left: &Device, right: &Device) -> std::cmp::Ordering {
    fn rank(device: &Device) -> u8 {
        match (device.connected, device.bonded) {
            (true, _) => 0,
            (false, true) => 1,
            (false, false) => 2,
        }
    }

    rank(left)
        .cmp(&rank(right))
        .then_with(|| band(right.rssi).cmp(&band(left.rssi)))
}

fn band(rssi: Option<i16>) -> Option<i16> {
    rssi.map(|rssi| rssi / 10)
}

fn is_device_path(adapter: &str, path: &str) -> bool {
    path.strip_prefix(adapter)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|segment| segment.starts_with("dev_") && !segment.contains('/'))
}

fn keep<T>(held: &mut Option<T>, from: Option<T>) {
    if from.is_some() {
        *held = from;
    }
}

fn merge_adapter(held: &mut AdapterProperties, from: AdapterProperties) {
    keep(&mut held.address, from.address);
    keep(&mut held.alias, from.alias);
    keep(&mut held.powered, from.powered);
    keep(&mut held.power_state, from.power_state);
    keep(&mut held.discoverable, from.discoverable);
    keep(&mut held.discoverable_timeout, from.discoverable_timeout);
}

fn merge_device(held: &mut DeviceProperties, from: DeviceProperties) {
    keep(&mut held.adapter, from.adapter);
    keep(&mut held.address, from.address);
    keep(&mut held.alias, from.alias);
    keep(&mut held.icon, from.icon);
    keep(&mut held.class, from.class);
    keep(&mut held.paired, from.paired);
    keep(&mut held.bonded, from.bonded);
    keep(&mut held.trusted, from.trusted);
    keep(&mut held.blocked, from.blocked);
    keep(&mut held.connected, from.connected);
    keep(&mut held.rssi, from.rssi);
    keep(&mut held.uuids, from.uuids);
}

fn merge_transport(held: &mut TransportProperties, from: TransportProperties) {
    keep(&mut held.device, from.device);
    keep(&mut held.codec, from.codec);
    keep(&mut held.configuration, from.configuration);
}

#[cfg(test)]
mod tests;
