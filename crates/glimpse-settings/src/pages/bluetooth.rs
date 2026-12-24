use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use glimpse_dbus::bluez::{DeviceIcon, Power};
use glimpse_services::{
    Adapter, AdapterId, BluetoothHandle, BluetoothState, Busy, Device, DeviceId, Failure, Hold,
    ServiceState,
};
use relm4::prelude::*;

use super::{Output, arrange, attempt, later, offer, open_filled};
use crate::bind::{Bindings, fill};
use crate::item::{Event, Item, List};
use crate::live::{Latest, SETTLE, each, follow, on_first_map};
use crate::rfkill::{self, Radios};
use crate::ui::ui;

const CONNECT_MS: u64 = 1600;
const NAME: usize = 64;

ui!(View: adw::ToolbarView = "bluetooth" {
    notice: adw::Banner,
    content: adw::PreferencesPage,
    adapter: adw::ComboRow,
    enabled: adw::SwitchRow,
    name: adw::EntryRow,
    visible: adw::SwitchRow,
    paired: adw::PreferencesGroup,
    nearby: adw::PreferencesGroup,
    scanning: adw::Spinner,
    detail: adw::Dialog,
    status: adw::ActionRow,
    busy: adw::Spinner,
    battery_row: adw::ActionRow,
    battery: gtk::LevelBar,
    battery_value: gtk::Label,
    address: adw::ActionRow,
    device_name: adw::EntryRow,
    trusted: adw::SwitchRow,
    toggle: adw::ButtonRow,
    forget: adw::ButtonRow,
});

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Switch {
    Power(AdapterId),
    Visible(AdapterId),
    Trusted(DeviceId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scan {
    Idle,
    Asked,
    Refused,
}

struct Name {
    row: adw::EntryRow,
    held: String,
}

impl Name {
    fn new(row: &adw::EntryRow) -> Self {
        Self {
            row: row.clone(),
            held: String::new(),
        }
    }

    fn show(&mut self, now: &str) {
        match self.row.text() == self.held {
            true => self.reset(now),
            false => self.held = now.to_owned(),
        }
    }

    fn reset(&mut self, now: &str) {
        if self.row.text() != now {
            fill(&self.row, now);
        }
        self.held = now.to_owned();
    }
}

pub struct Bluetooth {
    view: View,
    shown: bool,
    handle: Option<BluetoothHandle>,
    health: ServiceState,
    state: BluetoothState,
    radios: Radios,
    scan: Scan,
    asked: u64,
    latest: Latest<Switch, bool>,
    failures: HashMap<DeviceId, Failure>,
    opened: Option<Device>,
    quiet: Rc<Cell<bool>>,
    name: Name,
    device_name: Name,
    mine: Vec<DeviceId>,
    found: Vec<DeviceId>,
    paired: List,
    nearby: List,
}

pub enum Input {
    Shown(bool),
    State(BluetoothHandle, BluetoothState, ServiceState),
    Radios(Radios),
    Unblock,
    Refresh,
    Scanned(u64, bool),
    Adapter(u32),
    Enabled(bool),
    Visible(bool),
    Trusted(bool),
    Done(Switch, bool),
    Name(String),
    Rename(String),
    Named(String),
    Paired(Event),
    Nearby(Event),
    Toggle,
    Ask,
    Forget,
    Settled(DeviceId, Busy, Option<Failure>),
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Input")
    }
}

fn sample(at: usize) -> BluetoothState {
    let adapter = |hci: &str, alias: &str| Adapter {
        id: AdapterId::new(format!("/org/bluez/{hci}")),
        alias: alias.to_owned(),
        power: Power::On,
        discoverable: false,
        visible_for: Some(Duration::from_secs(180)),
    };
    let device = |name: &str, icon, address: &str, battery, mine, connected| Device {
        id: DeviceId::new(format!("/org/bluez/hci{at}/{name}")),
        address: address.to_owned(),
        name: name.to_owned(),
        icon,
        paired: mine,
        bonded: mine,
        trusted: mine,
        blocked: false,
        connected,
        battery,
        codec: None,
        rssi: None,
        profiles: Vec::new(),
        busy: None,
        failure: None,
    };
    use DeviceIcon::{Gamepad, Headphones, Keyboard, Mouse, Phone, Speakers};
    let devices = match at {
        0 => vec![
            device(
                "Headphones",
                Headphones,
                "00:00:5E:00:53:10",
                Some(82),
                true,
                true,
            ),
            device("Mouse", Mouse, "00:00:5E:00:53:11", Some(34), true, true),
            device("Keyboard", Keyboard, "00:00:5E:00:53:12", None, true, false),
            device("Phone", Phone, "00:00:5E:00:53:13", None, false, false),
            device("Speaker", Speakers, "00:00:5E:00:53:14", None, false, false),
        ],
        _ => vec![device(
            "Gamepad",
            Gamepad,
            "00:00:5E:00:53:20",
            Some(60),
            true,
            false,
        )],
    };
    let adapters = vec![adapter("hci0", "Built-in"), adapter("hci1", "USB Dongle")];
    BluetoothState {
        adapter: adapters.get(at).cloned(),
        adapters,
        devices,
        scan: Some(Hold::Held),
        confirm: None,
    }
}

fn mine(device: &Device) -> bool {
    device.paired || device.bonded || device.trusted
}

fn title(device: &Device) -> String {
    match glimpse_utils::clean(&device.name, NAME) {
        name if name.is_empty() => device.address.clone(),
        name => name,
    }
}

fn visible_for(adapter: &Adapter) -> String {
    let Some(time) = adapter.visible_for else {
        return String::new();
    };
    let minutes = time.as_secs().div_ceil(60);
    ngettext(
        "Turns off after {minutes} minute",
        "Turns off after {minutes} minutes",
        minutes as u32,
    )
    .replace("{minutes}", &minutes.to_string())
}

#[relm4::component(pub)]
impl SimpleComponent for Bluetooth {
    type Init = Rc<Bindings>;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            connect_map => Input::Shown(true),
            connect_unmap => Input::Shown(false),
            #[template_child]
            notice {
                #[watch]
                set_title: &model.notice().unwrap_or_default(),
                #[watch]
                set_revealed: model.notice().is_some(),
                #[watch]
                set_button_label: model.unblockable().then(|| gettext("Unblock")).as_deref(),
                connect_button_clicked => Input::Unblock,
            },
            #[template_child]
            content {
                #[watch]
                set_sensitive: model.health == ServiceState::Running
                    && model.state.adapter.is_some(),
            },
            #[template_child]
            adapter {
                connect_selected_notify[sender, quiet = model.quiet.clone()] => move |row| {
                    if !quiet.get() {
                        sender.input(Input::Adapter(row.selected()));
                    }
                },
            },
            #[template_child]
            enabled {
                #[watch]
                set_sensitive: model.power() != Some(Power::Blocked),
                connect_active_notify[sender, quiet = model.quiet.clone()] => move |row| {
                    if !quiet.get() {
                        sender.input(Input::Enabled(row.is_active()));
                    }
                },
            },
            #[template_child]
            name {
                connect_apply[sender] => move |row| {
                    sender.input(Input::Name(row.text().into()));
                },
            },
            #[template_child]
            visible {
                #[watch]
                set_sensitive: model.on(),
                #[watch]
                set_subtitle: &model.state.adapter.as_ref().map(visible_for).unwrap_or_default(),
                connect_active_notify[sender, quiet = model.quiet.clone()] => move |row| {
                    if !quiet.get() {
                        sender.input(Input::Visible(row.is_active()));
                    }
                },
            },
            #[template_child]
            paired {
                #[watch]
                set_visible: model.on(),
            },
            #[template_child]
            nearby {
                #[watch]
                set_visible: model.on(),
            },
            #[template_child]
            scanning {
                #[watch]
                set_visible: model.scanning(),
            },
            #[template_child]
            detail {
                #[watch]
                set_title: &model.opened.as_ref().map(title).unwrap_or_default(),
            },
            #[template_child]
            status {
                #[watch]
                set_subtitle: &model.opened.as_ref()
                    .map(|device| model.status(device))
                    .unwrap_or_default(),
            },
            #[template_child]
            busy {
                #[watch]
                set_visible: model.busy(),
            },
            #[template_child]
            battery_row {
                #[watch]
                set_visible: model.battery().is_some(),
            },
            #[template_child]
            battery {
                #[watch]
                set_value: model.battery().unwrap_or_default().into(),
            },
            #[template_child]
            battery_value {
                #[watch]
                set_label: &format!("{}\u{202f}%", model.battery().unwrap_or_default()),
            },
            #[template_child]
            address {
                #[watch]
                set_subtitle: model.opened.as_ref().map_or("", |device| &device.address),
            },
            #[template_child]
            device_name {
                connect_apply[sender] => move |row| {
                    sender.input(Input::Rename(row.text().into()));
                },
            },
            #[template_child]
            trusted {
                connect_active_notify[sender, quiet = model.quiet.clone()] => move |row| {
                    if !quiet.get() {
                        sender.input(Input::Trusted(row.is_active()));
                    }
                },
            },
            #[template_child]
            toggle {
                #[watch]
                set_title: &match model.opened.as_ref().is_some_and(|device| device.connected) {
                    true => gettext("Disconnect"),
                    false => gettext("Connect"),
                },
                #[watch]
                set_sensitive: !model.busy(),
                connect_activated => Input::Toggle,
            },
            #[template_child]
            forget {
                #[watch]
                set_sensitive: !model.busy(),
                connect_activated => Input::Ask,
            },
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let live = bindings.live();
        let mut model = Bluetooth {
            shown: false,
            handle: None,
            health: match live {
                true => ServiceState::Starting,
                false => ServiceState::Running,
            },
            state: BluetoothState::default(),
            radios: rfkill::UNKNOWN,
            scan: Scan::Idle,
            asked: 0,
            latest: Latest::default(),
            failures: HashMap::new(),
            opened: None,
            quiet: Rc::default(),
            name: Name::new(&root.name),
            device_name: Name::new(&root.device_name),
            mine: Vec::new(),
            found: Vec::new(),
            paired: List::new(&root.paired, sender.input_sender(), Input::Paired),
            nearby: List::new(&root.nearby, sender.input_sender(), Input::Nearby),
            view: root.clone(),
        };
        if live {
            let input = sender.input_sender().clone();
            let config = bindings.store().config();
            on_first_map(&*root, move || {
                let radios = input.clone();
                relm4::spawn(each(rfkill::radios(), move |now| {
                    radios.send(Input::Radios(*now)).is_ok()
                }));
                follow::<glimpse_services::Bluetooth>(
                    (*config).clone(),
                    |_| (),
                    move |handle, state, health| {
                        input.send(Input::State(handle, state, health)).is_ok()
                    },
                );
            });
        } else {
            model.take(sample(0));
        }
        model.render();
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Shown(shown) => {
                self.shown = shown;
                self.renew();
            }
            Input::State(handle, state, health) => {
                self.handle = Some(handle);
                self.health = health;
                self.take(state);
            }
            Input::Radios(radios) => self.radios = radios,
            Input::Unblock => {
                let work = async { Ok(rfkill::block(rfkill::Kind::Bluetooth, false).await?) };
                let failed = gettext("Could not switch Bluetooth");
                attempt(sender.output_sender(), None, failed, work);
            }
            Input::Refresh => {}
            Input::Scanned(asked, refused) => {
                if asked == self.asked && refused {
                    self.scan = Scan::Refused;
                } else if asked == self.asked {
                    self.scan = Scan::Idle;
                    if let Some(handle) = &self.handle {
                        self.take(handle.snapshot());
                    }
                }
            }
            Input::Adapter(at) => self.pick(at as usize, &sender),
            Input::Enabled(on) => self.switch(Switch::Power, on, &sender),
            Input::Visible(on) => self.switch(Switch::Visible, on, &sender),
            Input::Trusted(on) => {
                if let Some(device) = &self.opened {
                    self.flip(Switch::Trusted(device.id.clone()), on, &sender);
                }
            }
            Input::Done(key, accepted) => match self.latest.done(&key, accepted, Instant::now()) {
                Some(on) => self.send(key, on, &sender),
                None if accepted => {
                    let settled = SETTLE.as_millis() as u64 + 50;
                    later(settled, sender.input_sender(), Input::Refresh);
                }
                None => {}
            },
            Input::Name(name) => self.call(None, name, &sender),
            Input::Rename(name) => {
                let id = self.opened.as_ref().map(|device| device.id.clone());
                if id.is_some() {
                    self.call(id, name, &sender);
                }
            }
            Input::Named(applied) => {
                if self.name.row.text() == applied {
                    self.name.reset(&self.alias());
                }
                if self.device_name.row.text() == applied
                    && let Some(device) = &self.opened
                {
                    self.device_name.reset(&title(device));
                }
            }
            Input::Paired(Event::Activate(at)) => {
                let device = self.mine.get(at).and_then(|id| self.state.device(id));
                if let Some(device) = device.cloned() {
                    self.device_name.reset(&title(&device));
                    self.opened = Some(device);
                    open_filled(&self.view.detail, &*self.view);
                }
            }
            Input::Nearby(Event::Activate(at)) => {
                if let Some(id) = self.found.get(at).cloned() {
                    self.act(id, Busy::Pairing, &sender);
                }
            }
            Input::Paired(_) | Input::Nearby(_) => {}
            Input::Toggle => {
                if let Some(device) = &self.opened {
                    let busy = match device.connected {
                        true => Busy::Disconnecting,
                        false => Busy::Connecting,
                    };
                    self.act(device.id.clone(), busy, &sender);
                }
            }
            Input::Ask => self.ask(&sender),
            Input::Forget => {
                if let Some(device) = &self.opened {
                    self.act(device.id.clone(), Busy::Forgetting, &sender);
                }
            }
            Input::Settled(id, busy, failure) => {
                if let Some(failure) = failure {
                    self.failures.insert(id.clone(), failure);
                }
                if self.handle.is_none() {
                    self.pretend(&id, busy);
                }
            }
        }
        self.render();
        self.look(&sender);
    }
}

impl Bluetooth {
    fn power(&self) -> Option<Power> {
        self.state.adapter.as_ref().map(|adapter| adapter.power)
    }

    fn on(&self) -> bool {
        self.power() == Some(Power::On)
    }

    fn alias(&self) -> String {
        let adapter = self.state.adapter.as_ref();
        adapter
            .map(|adapter| glimpse_utils::clean(&adapter.alias, NAME))
            .unwrap_or_default()
    }

    fn notice(&self) -> Option<String> {
        match self.health {
            ServiceState::Starting => None,
            ServiceState::Degraded { .. } | ServiceState::Stopped { .. } => {
                Some(gettext("The Bluetooth service isn't running"))
            }
            ServiceState::Running => match self.power() {
                None => Some(gettext("No Bluetooth adapter found")),
                Some(Power::Blocked) => Some(gettext(
                    "Bluetooth is blocked by airplane mode or a switch on this computer",
                )),
                Some(_) => None,
            },
        }
    }

    fn unblockable(&self) -> bool {
        self.radios.bluetooth
            && self.health == ServiceState::Running
            && self.power() == Some(Power::Blocked)
    }

    fn scanning(&self) -> bool {
        self.state.scanning() || self.scan == Scan::Asked
    }

    fn busy(&self) -> bool {
        let device = self.opened.as_ref();
        device.is_some_and(|device| device.busy.is_some())
    }

    fn battery(&self) -> Option<u8> {
        self.opened.as_ref().and_then(|device| device.battery)
    }

    fn status(&self, device: &Device) -> String {
        if device.busy.is_some() {
            return String::new();
        }
        match self.failures.get(&device.id) {
            Some(failure) => failure.text(),
            None if device.connected => gettext("Connected"),
            None if mine(device) => gettext("Not Connected"),
            None => String::new(),
        }
    }

    fn item(&self, id: &DeviceId) -> Option<Item> {
        let device = self.state.device(id)?;
        Some(Item {
            subtitle: self.status(device),
            icon: Some(device.icon.icon_name()),
            value: match device.battery {
                Some(level) if device.connected => format!("{level}\u{202f}%"),
                _ => String::new(),
            },
            busy: device.busy.is_some(),
            activatable: true,
            opens: mine(device),
            ..Item::new(title(device))
        })
    }

    fn take(&mut self, state: BluetoothState) {
        let adapter = |state: &BluetoothState| {
            let adapter = state.adapter.as_ref();
            adapter.map(|adapter| (adapter.id.clone(), adapter.power))
        };
        let (before, after) = (adapter(&self.state), adapter(&state));
        if before != after {
            self.renew();
        }
        for device in &self.state.devices {
            if device.busy == Some(Busy::Connecting)
                && let Some(now) = state.device(&device.id)
                && now.busy.is_none()
                && let Some(failure) = now.failure
            {
                self.failures.insert(now.id.clone(), failure);
            }
        }
        let joined = |state: &BluetoothState, id: &DeviceId| {
            let device = state.device(id);
            device.is_some_and(|device| mine(device) && device.connected)
        };
        self.failures
            .retain(|id, _| joined(&self.state, id) || !joined(&state, id));
        self.state = state;
        if before.map(|(id, _)| id) != after.map(|(id, _)| id) {
            self.latest = Latest::default();
            self.name.reset(&self.alias());
        }
        if let Some(opened) = &mut self.opened {
            match self.state.device(&opened.id) {
                Some(device) => *opened = device.clone(),
                None if self.view.detail.is_mapped() => {
                    self.view.detail.close();
                }
                None => {}
            }
        }
    }

    fn renew(&mut self) {
        self.asked += 1;
        self.scan = Scan::Idle;
    }

    fn look(&mut self, sender: &ComponentSender<Self>) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        if !self.shown {
            if self.state.scanning() {
                relm4::spawn(async move { handle.stop_scan().await });
            }
            return;
        }
        if !self.on() || self.state.scanning() || self.scan != Scan::Idle {
            return;
        }
        self.scan = Scan::Asked;
        let (asked, input) = (self.asked, sender.input_sender().clone());
        relm4::spawn(async move {
            let refused = handle.start_scan(Hold::Held).await.is_err();
            let _ = input.send(Input::Scanned(asked, refused));
        });
    }

    fn pick(&mut self, at: usize, sender: &ComponentSender<Self>) {
        let Some(id) = self.state.adapters.get(at).map(|adapter| &adapter.id) else {
            return;
        };
        let Some(handle) = self.handle.clone() else {
            self.take(sample(at));
            return;
        };
        let (id, input) = (id.clone(), sender.input_sender().clone());
        relm4::spawn(async move {
            if let Err(error) = handle.follow(id).await {
                tracing::warn!(%error, "the adapter was not chosen");
            }
            let _ = input.send(Input::Refresh);
        });
    }

    fn switch(&mut self, key: fn(AdapterId) -> Switch, on: bool, sender: &ComponentSender<Self>) {
        if let Some(adapter) = &self.state.adapter {
            self.flip(key(adapter.id.clone()), on, sender);
        }
    }

    fn flip(&mut self, key: Switch, on: bool, sender: &ComponentSender<Self>) {
        if let Some(on) = self.latest.push(key.clone(), on) {
            self.send(key, on, sender);
        }
    }

    fn send(&mut self, key: Switch, on: bool, sender: &ComponentSender<Self>) {
        let input = sender.input_sender().clone();
        let Some(handle) = self.handle.clone() else {
            match (&key, &mut self.state.adapter) {
                (Switch::Power(_), Some(adapter)) => adapter.power = Power::from_powered(on),
                (Switch::Visible(_), Some(adapter)) => adapter.discoverable = on,
                (Switch::Trusted(_), _) => {
                    if let Some(device) = &mut self.opened {
                        device.trusted = on;
                    }
                }
                _ => {}
            }
            let _ = input.send(Input::Done(key, true));
            return;
        };
        let output = sender.output_sender().clone();
        relm4::spawn(async move {
            let answer = match &key {
                Switch::Power(_) => handle.set_powered(on).await,
                Switch::Visible(_) => handle.set_discoverable(on).await,
                Switch::Trusted(id) => handle.set_trusted(id.clone(), on).await,
            };
            if let Err(error) = &answer {
                tracing::warn!(%error, "a bluetooth setting was refused");
                let _ = output.send(Output::Toast(match key {
                    Switch::Power(_) => gettext("Could not switch Bluetooth"),
                    _ => gettext("Could not change that setting"),
                }));
            }
            let _ = input.send(Input::Done(key, answer.is_ok()));
        });
    }

    fn call(&mut self, device: Option<DeviceId>, name: String, sender: &ComponentSender<Self>) {
        let input = sender.input_sender().clone();
        let Some(handle) = self.handle.clone() else {
            match (device, &mut self.state.adapter) {
                (Some(id), _) => {
                    let mut devices = self.state.devices.iter_mut();
                    if let Some(device) = devices.find(|device| device.id == id) {
                        device.name = name;
                        self.opened = Some(device.clone());
                    }
                }
                (None, Some(adapter)) => adapter.alias = name,
                (None, None) => {}
            }
            return;
        };
        let output = sender.output_sender().clone();
        relm4::spawn(async move {
            let answer = match device {
                Some(id) => handle.rename(id, name.clone()).await,
                None => handle.set_name(name.clone()).await,
            };
            match answer {
                Ok(()) => tokio::time::sleep(SETTLE).await,
                Err(error) => {
                    tracing::warn!(%error, "a bluetooth name was refused");
                    let failed = gettext("Could not change the name");
                    let _ = output.send(Output::Toast(failed));
                }
            }
            let _ = input.send(Input::Named(name));
        });
    }

    fn act(&mut self, id: DeviceId, busy: Busy, sender: &ComponentSender<Self>) {
        let mut devices = self.state.devices.iter_mut();
        let Some(device) = devices.find(|device| device.id == id && device.busy.is_none()) else {
            return;
        };
        self.failures.remove(&id);
        let input = sender.input_sender().clone();
        let Some(handle) = self.handle.clone() else {
            device.busy = Some(busy);
            self.take(self.state.clone());
            later(CONNECT_MS, &input, Input::Settled(id, busy, None));
            return;
        };
        relm4::spawn(async move {
            let answer = match busy {
                Busy::Connecting => handle.connect(id.clone()).await,
                Busy::Disconnecting => handle.disconnect(id.clone()).await,
                Busy::Pairing => handle.pair(id.clone()).await,
                Busy::Forgetting => handle.forget(id.clone(), true).await,
            };
            let failure = answer.err().and_then(|error| {
                tracing::warn!(%error, "a bluetooth device did not answer as asked");
                error.failure()
            });
            let _ = input.send(Input::Settled(id, busy, failure));
        });
    }

    fn pretend(&mut self, id: &DeviceId, busy: Busy) {
        let mut state = self.state.clone();
        state
            .devices
            .retain(|device| device.id != *id || busy != Busy::Forgetting);
        for device in state.devices.iter_mut().filter(|device| device.id == *id) {
            device.busy = None;
            device.connected = busy != Busy::Disconnecting;
            (device.paired, device.trusted) = (true, true);
        }
        self.take(state);
    }

    fn ask(&self, sender: &ComponentSender<Self>) {
        let Some(device) = &self.opened else {
            return;
        };
        let body = gettext(
            "To use “{name}” again, you will have to pair it, with the device in pairing mode.",
        )
        .replace("{name}", &title(device));
        let input = sender.input_sender().clone();
        let (heading, accept) = (gettext("Forget This Device?"), gettext("Forget"));
        super::ask(&self.view.detail, &heading, &body, &accept, move || {
            let _ = input.send(Input::Forget);
        });
    }

    fn render(&mut self) {
        let now = Instant::now();
        self.quiet.set(true);
        let (mut on, mut visible) = (false, false);
        if let Some(adapter) = &self.state.adapter {
            on = matches!(adapter.power, Power::On | Power::Enabling);
            on = self
                .latest
                .shown(&Switch::Power(adapter.id.clone()), on, now);
            let key = Switch::Visible(adapter.id.clone());
            visible = self.latest.shown(&key, adapter.discoverable, now);
        }
        self.view.enabled.set_active(on);
        self.view.visible.set_active(visible);
        if let Some(device) = &self.opened {
            let key = Switch::Trusted(device.id.clone());
            let trusted = self.latest.shown(&key, device.trusted, now);
            self.view.trusted.set_active(trusted);
            self.device_name.show(&title(device));
        }
        self.name.show(&self.alias());

        let adapters = &self.state.adapters;
        let names: Vec<String> = adapters
            .iter()
            .map(|adapter| {
                let alias = glimpse_utils::clean(&adapter.alias, NAME);
                format!("{alias} ({})", adapter.id.name())
            })
            .collect();
        let followed = self.state.adapter.as_ref();
        let at = adapters
            .iter()
            .position(|adapter| Some(adapter) == followed);
        offer(&self.view.adapter, &names, at);
        self.quiet.set(false);
        self.view.adapter.set_visible(names.len() > 1);

        let mut own: Vec<&Device> = self.state.devices.iter().filter(|it| mine(it)).collect();
        own.sort_by_cached_key(|it| (!it.connected, title(it).to_lowercase(), it.address.clone()));
        self.mine = own.into_iter().map(|device| device.id.clone()).collect();
        let near = self.state.devices.iter().filter(|device| !mine(device));
        self.found = arrange(&self.found, near.map(|device| device.id.clone()));
        let rows = |ids: &[DeviceId], empty: String| match ids.is_empty() {
            true => vec![Item::empty(empty)],
            false => ids.iter().filter_map(|id| self.item(id)).collect(),
        };
        let paired = rows(&self.mine, gettext("No paired devices"));
        let nearby = rows(
            &self.found,
            match self.scanning() {
                true => gettext("Looking for devices…"),
                false => gettext("No devices found"),
            },
        );
        self.paired.show(paired);
        self.nearby.show(nearby);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/pages/bluetooth.rs"]
mod tests;
