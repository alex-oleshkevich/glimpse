use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_dbus::network_manager::Security;
use glimpse_services::{
    Access, Hotspot, NetworkBusy, NetworkChange, NetworkError, NetworkFailure, NetworkHandle,
    NetworkId, NetworkOptions, NetworkState, Radio, Saved, ServiceState, Share, WifiAdapter,
};
use relm4::prelude::*;

use super::{Output, arrange, ask, later, offer, open_filled, require};
use crate::bind::Bindings;
use crate::ip::{Ip, ip};
use crate::item::{Event, Item, List};
use crate::live::{Latest, SETTLE, each, follow, on_first_map};
use crate::qr;
use crate::rfkill::{self, Radios};
use crate::ui::ui;
use crate::widgets::{DialogRow, SettingsDialog};

const CONNECT_MS: u64 = 1400;
const SCAN_MS: u64 = 10_000;
const RESCAN_MS: u64 = 15_000;
const NAME_BYTES: usize = 32;
const HIDDEN: [Security; 3] = [Security::Open, Security::Wpa2, Security::Wpa3];

ui!(View: adw::ToolbarView = "wifi" {
    banner: adw::Banner,
    adapter: adw::ComboRow,
    enabled: adw::SwitchRow,
    airplane: adw::SwitchRow,
    networks: adw::PreferencesGroup,
    scanning: adw::Spinner,
    more: adw::PreferencesGroup,
    hidden: adw::ActionRow,
    hotspot: adw::ActionRow,
    share_hotspot: adw::ActionRow,
    saved: adw::PreferencesGroup,
    saved_row: DialogRow,
    saved_dialog: adw::Dialog,
    detail: adw::Dialog,
    status: adw::ActionRow,
    busy: adw::Spinner,
    signal: adw::ActionRow,
    security: adw::ActionRow,
    address: adw::ActionRow,
    autoconnect: adw::SwitchRow,
    metered: adw::SwitchRow,
    share: adw::ActionRow,
    toggle: adw::ButtonRow,
    forget: adw::ButtonRow,
    ip_method: adw::ComboRow,
    ip_manual: adw::PreferencesGroup,
    ip_address: adw::EntryRow,
    ip_netmask: adw::EntryRow,
    ip_gateway: adw::EntryRow,
    ip_auto_dns: adw::SwitchRow,
    ip_dns: adw::EntryRow,
    ip_ipv6: adw::ComboRow,
    ip_mac: adw::ComboRow,
    ip_apply: gtk::Button,
});

ui!(HiddenDialog: SettingsDialog = "wifi_hidden" {
    name: adw::EntryRow,
    security: adw::ComboRow,
});

ui!(HotspotDialog: SettingsDialog = "wifi_hotspot" {
    name: adw::EntryRow,
    password: adw::PasswordEntryRow,
});

ui!(ShareDialog: SettingsDialog = "wifi_share" {
    code: gtk::Picture,
    name: adw::ActionRow,
    password: adw::ActionRow,
});

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Switch {
    Wifi,
    Airplane,
    Autoconnect(NetworkId),
    Metered(NetworkId),
}

pub enum Act {
    Join(NetworkId),
    Connect(NetworkId),
    Hidden(String, Security),
    Disconnect(NetworkId),
    Forget(NetworkId),
    Hotspot(String, String),
}

pub struct Wifi {
    view: View,
    ip: Rc<Ip>,
    shown: bool,
    handle: Option<NetworkHandle>,
    health: ServiceState,
    state: NetworkState,
    radios: Radios,
    dnsmasq: bool,
    looks: u64,
    scanning: bool,
    latest: Latest<Switch, bool>,
    looked_for: Option<(String, Security)>,
    opened: Option<NetworkId>,
    metered: bool,
    quiet: Rc<Cell<bool>>,
    found: Vec<String>,
    mine: Vec<NetworkId>,
    networks: List,
    saved: List,
}

pub enum Input {
    Shown(bool),
    State(NetworkHandle, Box<NetworkState>, ServiceState),
    Radios(Radios),
    Refresh,
    Look(u64),
    Looked(u64),
    Banner,
    Adapter(u32),
    Flip(Switch, bool),
    Detail(fn(NetworkId) -> Switch, bool),
    Done(Switch, bool, bool),
    Network(Event),
    ShowSaved,
    Saved(Event),
    Filled(NetworkId, Box<NetworkOptions>),
    Toggle,
    Ask,
    Act(Act),
    Joined(NetworkId),
    Apply(Box<NetworkChange>),
    Applied(NetworkId, Result<(), String>),
    Share,
    ShareHotspot,
    Shared(Box<Share>),
    Hidden,
    Hotspot,
    HotspotFilled(Option<Box<Share>>),
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Input")
    }
}

fn sample(at: usize) -> NetworkState {
    use Security::{Enterprise, Open, Wpa2, Wpa3};
    let adapter = |interface: &str, usb| WifiAdapter {
        id: NetworkId::new(interface),
        interface: interface.to_owned(),
        usb,
        hotspot: true,
    };
    let networks = match at {
        0 => vec![
            network("Birch", 88, Wpa3, true),
            network("Cedar", 71, Wpa2, false),
            network("Linden 5G", 44, Wpa2, true),
            network("Campus", 39, Enterprise, false),
            network("Station Free Wi-Fi", 18, Open, false),
        ],
        _ => vec![
            network("Birch", 61, Wpa3, true),
            network("Maple", 35, Wpa2, false),
        ],
    };
    let adapters = vec![adapter("wlp99s0", false), adapter("wlan1", true)];
    let state = NetworkState {
        networking: true,
        wifi: Some(Radio {
            enabled: true,
            hardware_enabled: true,
        }),
        adapter: adapters.get(at).map(|adapter| adapter.id.clone()),
        adapters,
        networks,
        ..NetworkState::default()
    };
    match at {
        0 => joined(state, &NetworkId::new("Birch")),
        _ => state,
    }
}

fn network(name: &str, strength: u8, security: Security, saved: bool) -> Access {
    Access {
        id: NetworkId::new(name),
        ssid: Some(name.to_owned()),
        bssid: None,
        strength,
        band: Default::default(),
        security,
        active: false,
        saved: saved.then(|| NetworkId::new(name)),
        address: None,
        busy: None,
        failure: None,
    }
}

fn joined(mut state: NetworkState, id: &NetworkId) -> NetworkState {
    for access in &mut state.networks {
        access.busy = None;
        access.active = access.id == *id;
        access.address = access.active.then(|| "192.168.1.24".to_owned());
        if access.active {
            access.saved = Some(id.clone());
        }
    }
    let known = state
        .networks
        .iter()
        .filter(|access| access.saved.is_some());
    state.known = known.map(remembered).collect();
    state
}

fn remembered(access: &Access) -> Saved {
    Saved {
        id: access.id.clone(),
        name: access.ssid.clone(),
        ssid: access.ssid.clone(),
        kind: "802-11-wireless".to_owned(),
        uuid: None,
        security: access.security,
        autoconnect: true,
        in_range: true,
        active: access.active,
        busy: None,
        failure: None,
    }
}

fn key(access: &Access) -> String {
    let id = || access.id.as_str().to_owned();
    access.ssid.clone().unwrap_or_else(id)
}

fn title(access: &Access) -> String {
    let nameless = || gettext("Hidden Network");
    access.ssid.clone().unwrap_or_else(nameless)
}

fn name(saved: &Saved) -> String {
    saved.name.clone().unwrap_or_else(|| gettext("Network"))
}

fn strength(strength: u8) -> String {
    match strength {
        75.. => gettext("Excellent"),
        50.. => gettext("Good"),
        25.. => gettext("Fair"),
        _ => gettext("Weak"),
    }
}

fn protection(security: Security) -> String {
    match security {
        Security::Open => gettext("None"),
        Security::Owe => gettext("Enhanced Open"),
        Security::Wep => "WEP".to_owned(),
        Security::Wpa => gettext("WPA Personal"),
        Security::Wpa2 => gettext("WPA2 Personal"),
        Security::Wpa3 => gettext("WPA3 Personal"),
        Security::Enterprise => gettext("Enterprise"),
    }
}

fn label(adapter: &WifiAdapter) -> String {
    let name = match adapter.usb {
        true => gettext("USB Wi-Fi ({interface})"),
        false => gettext("Wi-Fi ({interface})"),
    };
    name.replace("{interface}", &adapter.interface)
}

fn reason(error: &NetworkError) -> String {
    tracing::warn!(%error, "a network command failed");
    error.failure().unwrap_or(NetworkFailure::Unknown).text()
}

fn is_hotspot(name: &str, password: &str) -> bool {
    let named = !name.trim().is_empty() && name.len() <= NAME_BYTES;
    let printable = |character: char| character.is_ascii_graphic() || character == ' ';
    named && (8..64).contains(&password.len()) && password.chars().all(printable)
}

fn has_dnsmasq() -> bool {
    gtk::glib::find_program_in_path("dnsmasq").is_some() || Path::new("/usr/sbin/dnsmasq").exists()
}

#[relm4::component(pub)]
impl SimpleComponent for Wifi {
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
            banner {
                set_use_markup: false,
                #[watch]
                set_title: &model.notice().unwrap_or_default().0,
                #[watch]
                set_button_label: model.notice().unwrap_or_default().1.as_deref(),
                #[watch]
                set_revealed: model.notice().is_some(),
                connect_button_clicked => Input::Banner,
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
                set_sensitive: model.running() && model.state.wifi.is_some_and(|wifi| !wifi.blocked()),
                connect_active_notify[sender, quiet = model.quiet.clone()] => move |row| {
                    if !quiet.get() {
                        sender.input(Input::Flip(Switch::Wifi, row.is_active()));
                    }
                },
            },
            #[template_child]
            airplane {
                #[watch]
                set_visible: model.radios.kinds > 1,
                connect_active_notify[sender, quiet = model.quiet.clone()] => move |row| {
                    if !quiet.get() {
                        sender.input(Input::Flip(Switch::Airplane, row.is_active()));
                    }
                },
            },
            #[template_child]
            networks {
                #[watch]
                set_visible: model.on() && !model.busy_as_hotspot(),
            },
            #[template_child]
            scanning {
                #[watch]
                set_visible: model.scanning,
            },
            #[template_child]
            more {
                #[watch]
                set_visible: model.on(),
            },
            #[template_child]
            saved_row {
                #[watch]
                set_value: model.mine.len().to_string(),
                connect_activated => Input::ShowSaved,
            },
            #[template_child]
            hidden {
                connect_activated => Input::Hidden,
            },
            #[template_child]
            hotspot {
                #[watch]
                set_visible: model.hotspot().is_none(),
                #[watch]
                set_sensitive: model.no_hotspot().is_none(),
                #[watch]
                set_subtitle: &model.hotspot_status(),
                connect_activated => Input::Hotspot,
            },
            #[template_child]
            share_hotspot {
                #[watch]
                set_visible: model.hotspot().is_some(),
                connect_activated => Input::ShareHotspot,
            },
            #[template_child]
            detail {
                #[watch]
                set_title: &model.chosen().map(|saved| model.called(saved)).unwrap_or_default(),
            },
            #[template_child]
            status {
                #[watch]
                set_subtitle: &model.chosen().map(|saved| model.status(saved)).unwrap_or_default(),
            },
            #[template_child]
            busy {
                #[watch]
                set_visible: model.chosen().is_some_and(|saved| model.busy(saved)),
            },
            #[template_child]
            signal {
                #[watch]
                set_visible: model.in_range().is_some(),
                #[watch]
                set_subtitle: &model.in_range()
                    .map(|access| strength(access.strength))
                    .unwrap_or_default(),
            },
            #[template_child]
            security {
                #[watch]
                set_subtitle: &model.chosen()
                    .map(|saved| protection(saved.security))
                    .unwrap_or_default(),
            },
            #[template_child]
            address {
                #[watch]
                set_visible: model.address().is_some(),
                #[watch]
                set_subtitle: model.address().unwrap_or_default(),
            },
            #[template_child]
            autoconnect {
                connect_active_notify[sender, quiet = model.quiet.clone()] => move |row| {
                    if !quiet.get() {
                        sender.input(Input::Detail(Switch::Autoconnect, row.is_active()));
                    }
                },
            },
            #[template_child]
            metered {
                connect_active_notify[sender, quiet = model.quiet.clone()] => move |row| {
                    if !quiet.get() {
                        sender.input(Input::Detail(Switch::Metered, row.is_active()));
                    }
                },
            },
            #[template_child]
            share {
                #[watch]
                set_visible: model.chosen().is_some_and(|saved| !saved.security.is_enterprise()),
                connect_activated => Input::Share,
            },
            #[template_child]
            toggle {
                #[watch]
                set_title: &match model.connected() {
                    true => gettext("Disconnect"),
                    false => gettext("Connect"),
                },
                #[watch]
                set_sensitive: !model.chosen().is_some_and(|saved| model.busy(saved)),
                connect_activated => Input::Toggle,
            },
            #[template_child]
            forget {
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
        let input = sender.input_sender().clone();
        let applied = input.clone();
        let mut model = Wifi {
            ip: ip!(root).connect(move |change| {
                let _ = applied.send(Input::Apply(Box::new(change)));
            }),
            shown: false,
            handle: None,
            health: match live {
                true => ServiceState::Starting,
                false => ServiceState::Running,
            },
            state: NetworkState::default(),
            radios: match live {
                true => rfkill::UNKNOWN,
                false => Radios {
                    kinds: 2,
                    ..rfkill::UNKNOWN
                },
            },
            dnsmasq: true,
            looks: 0,
            scanning: false,
            latest: Latest::default(),
            looked_for: None,
            opened: None,
            metered: false,
            quiet: Rc::default(),
            found: Vec::new(),
            mine: Vec::new(),
            networks: List::new(&root.networks, sender.input_sender(), Input::Network),
            saved: List::new(&root.saved, sender.input_sender(), Input::Saved),
            view: root.clone(),
        };
        if live {
            let config = bindings.store().config();
            on_first_map(&*root, move || {
                let radios = input.clone();
                relm4::spawn(each(rfkill::radios(), move |now| {
                    radios.send(Input::Radios(*now)).is_ok()
                }));
                follow::<glimpse_services::Network>(
                    (*config).clone(),
                    |_| (),
                    move |handle, state, health| {
                        let state = Box::new(state);
                        input.send(Input::State(handle, state, health)).is_ok()
                    },
                );
            });
        } else {
            model.state = sample(0);
        }
        model.render();
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Shown(shown) => {
                self.shown = shown;
                self.dnsmasq = self.handle.is_none() || has_dnsmasq();
                self.look(&sender);
                if let (false, Some(handle)) = (shown, self.handle.clone()) {
                    relm4::spawn(async move { handle.stop_scan().await });
                }
            }
            Input::State(handle, state, health) => {
                if self.handle.replace(handle).is_none() {
                    self.dnsmasq = has_dnsmasq();
                }
                self.take(*state, health, &sender);
            }
            Input::Radios(radios) => self.radios = radios,
            Input::Refresh => {}
            Input::Look(looks) => {
                if looks == self.looks {
                    self.ask_for_networks(&sender);
                }
            }
            Input::Looked(looks) => {
                if looks == self.looks {
                    self.scanning = false;
                }
            }
            Input::Banner => match (self.hotspot(), &self.state.sign_in) {
                (Some(hotspot), _) => {
                    let id = hotspot.profile.clone();
                    self.act(Act::Disconnect(id), &sender);
                }
                (None, Some(address)) => {
                    let window = self.view.root().and_downcast::<gtk::Window>();
                    gtk::UriLauncher::new(address).launch(
                        window.as_ref(),
                        gtk::gio::Cancellable::NONE,
                        |opened| {
                            if let Err(error) = opened {
                                tracing::warn!(%error, "cannot open the sign-in page");
                            }
                        },
                    );
                }
                (None, None) => {}
            },
            Input::Adapter(at) => self.pick(at as usize, &sender),
            Input::Flip(key, on) => self.flip(key, on, &sender),
            Input::Detail(key, on) => {
                if let Some(id) = self.opened.clone() {
                    self.flip(key(id), on, &sender);
                }
            }
            Input::Done(key, on, accepted) => {
                if accepted
                    && matches!(&key, Switch::Metered(id) if self.opened.as_ref() == Some(id))
                {
                    self.metered = on;
                }
                match self.latest.done(&key, accepted, Instant::now()) {
                    Some(on) => self.send(key, on, &sender),
                    None if accepted => {
                        let settled = SETTLE.as_millis() as u64 + 50;
                        later(settled, sender.input_sender(), Input::Refresh);
                    }
                    None => {}
                }
            }
            Input::Network(Event::Activate(at)) => {
                let held = self.found.get(at);
                let access = held.and_then(|held| {
                    let mut networks = self.state.networks.iter();
                    networks.find(|access| key(access) == *held)
                });
                match access.map(|access| (access.active, access.busy, access.saved.clone())) {
                    Some((true, _, Some(id))) => self.open(id, &sender),
                    Some((false, None, _)) => {
                        let id = access.map(|access| access.id.clone());
                        id.into_iter()
                            .for_each(|id| self.act(Act::Join(id), &sender));
                    }
                    _ => {}
                }
            }
            Input::ShowSaved => self.view.saved_dialog.present(Some(&*self.view)),
            Input::Saved(Event::Activate(at)) => {
                if let Some(id) = self.mine.get(at).cloned() {
                    self.open(id, &sender);
                }
            }
            Input::Network(_) | Input::Saved(_) => {}
            Input::Filled(id, options) => {
                self.metered = options.metered == Some(true);
                self.ip.show(&options);
                self.opened = Some(id);
                open_filled(&self.view.detail, &*self.view);
            }
            Input::Toggle => {
                if let Some(id) = self.opened.clone() {
                    let act = match self.connected() {
                        true => Act::Disconnect(id),
                        false => Act::Connect(id),
                    };
                    self.act(act, &sender);
                }
            }
            Input::Ask => {
                if let Some(saved) = self.chosen() {
                    let (id, input) = (saved.id.clone(), sender.input_sender().clone());
                    let body = gettext("The password and the settings of “{name}” are deleted.");
                    let body = body.replace("{name}", &self.called(saved));
                    let (heading, accept) = (gettext("Forget This Network?"), gettext("Forget"));
                    ask(&self.view.detail, &heading, &body, &accept, move || {
                        let _ = input.send(Input::Act(Act::Forget(id.clone())));
                    });
                }
            }
            Input::Act(act) => self.act(act, &sender),
            Input::Joined(id) => {
                let state = joined(self.state.clone(), &id);
                self.take(state, ServiceState::Running, &sender);
            }
            Input::Apply(change) => {
                if let Some(id) = self.opened.clone() {
                    let (handle, input) = (self.handle.clone(), sender.input_sender().clone());
                    relm4::spawn(async move {
                        let answer = match handle {
                            Some(handle) => handle.edit(id.clone(), *change).await,
                            None => Ok(()),
                        };
                        let answer = answer.map_err(|error| reason(&error));
                        let _ = input.send(Input::Applied(id, answer));
                    });
                }
            }
            Input::Applied(id, answer) => {
                let title = match answer {
                    Ok(()) => {
                        if self.opened == Some(id) {
                            self.view.detail.close();
                        }
                        gettext("IP settings applied")
                    }
                    Err(reason) => {
                        self.ip.check();
                        reason
                    }
                };
                let _ = sender.output(Output::Toast(title));
            }
            Input::Share => {
                if let Some(id) = self.opened.clone() {
                    self.share(id, &sender);
                }
            }
            Input::ShareHotspot => {
                if let Some(id) = self.hotspot().map(|hotspot| hotspot.profile.clone()) {
                    self.share(id, &sender);
                }
            }
            Input::Shared(share) => self.show_code(&share),
            Input::Hidden => {
                let ui = <HiddenDialog as relm4::WidgetTemplate>::init(());
                require(&[&ui.name], &ui.accept_button());
                let (name, security) = (ui.name.clone(), ui.security.clone());
                let input = sender.input_sender().clone();
                ui.connect_accepted(move |_| {
                    let security = HIDDEN.get(security.selected() as usize);
                    let security = security.copied().unwrap_or(Security::Wpa2);
                    let _ = input.send(Input::Act(Act::Hidden(name.text().into(), security)));
                });
                ui.present(Some(&*self.view));
            }
            Input::Hotspot => {
                let held = self.state.hotspot.as_ref();
                let held = held.map(|hotspot| hotspot.profile.clone());
                let (handle, input) = (self.handle.clone(), sender.input_sender().clone());
                relm4::spawn(async move {
                    let share = match (handle, held) {
                        (Some(handle), Some(id)) => handle.share(id).await.ok(),
                        _ => None,
                    };
                    let _ = input.send(Input::HotspotFilled(share.map(Box::new)));
                });
            }
            Input::HotspotFilled(share) => self.ask_for_hotspot(share.as_deref(), &sender),
        }
        self.render();
    }
}

impl Wifi {
    fn running(&self) -> bool {
        self.health == ServiceState::Running
    }

    fn on(&self) -> bool {
        let wifi = self.state.wifi.filter(|_| self.running());
        wifi.is_some_and(|wifi| wifi.enabled && !wifi.blocked())
    }

    fn hotspot(&self) -> Option<&Hotspot> {
        let hotspot = self.state.hotspot.as_ref();
        hotspot.filter(|hotspot| hotspot.device.is_some())
    }

    fn busy_as_hotspot(&self) -> bool {
        let device = self.hotspot().and_then(|hotspot| hotspot.device.as_ref());
        device.is_some() && device == self.state.adapter.as_ref()
    }

    fn no_hotspot(&self) -> Option<String> {
        let mut adapters = self.state.adapters.iter();
        let adapter = adapters.find(|one| Some(&one.id) == self.state.adapter.as_ref());
        if adapter.is_some_and(|adapter| !adapter.hotspot) {
            return Some(gettext("This adapter can't run a hotspot"));
        }
        (!self.dnsmasq).then(|| gettext("Needs the dnsmasq package"))
    }

    fn hotspot_status(&self) -> String {
        let failure = self.state.hotspot.as_ref().and_then(|one| one.failure);
        self.no_hotspot()
            .or_else(|| failure.map(NetworkFailure::text))
            .unwrap_or_default()
    }

    fn notice(&self) -> Option<(String, Option<String>)> {
        match self.health {
            ServiceState::Starting => return None,
            ServiceState::Degraded { .. } | ServiceState::Stopped { .. } => {
                return Some((gettext("NetworkManager isn't running"), None));
            }
            ServiceState::Running => {}
        }
        let Some(wifi) = self.state.wifi else {
            let text = gettext("NetworkManager doesn't manage this adapter");
            return Some((text, None));
        };
        if wifi.blocked() {
            let text = gettext("Wi-Fi is off by a switch on this computer");
            return Some((text, None));
        }
        if let Some(hotspot) = self.hotspot() {
            let text = gettext("Hotspot “{name}” is on").replace("{name}", &hotspot.name);
            return Some((text, Some(gettext("Turn Off"))));
        }
        self.state.sign_in.as_ref().map(|_| {
            let text = gettext("This network needs you to sign in");
            (text, Some(gettext("Sign In")))
        })
    }

    fn chosen(&self) -> Option<&Saved> {
        let id = self.opened.as_ref()?;
        self.state.known.iter().find(|saved| saved.id == *id)
    }

    fn access(&self, saved: &Saved) -> Option<&Access> {
        let mut networks = self.state.networks.iter();
        networks.find(|access| access.saved.as_ref() == Some(&saved.id))
    }

    fn is_up(&self, saved: &Saved) -> bool {
        self.access(saved).is_some_and(|access| access.active)
    }

    fn hidden(&self) -> Option<&Saved> {
        let (ssid, security) = self.looked_for.as_ref()?;
        let mut known = self.state.known.iter();
        known.find(|saved| saved.ssid.as_ref() == Some(ssid) && saved.security == *security)
    }

    fn in_range(&self) -> Option<&Access> {
        self.chosen().and_then(|saved| self.access(saved))
    }

    fn address(&self) -> Option<&str> {
        self.in_range()?.address.as_deref()
    }

    fn connected(&self) -> bool {
        self.chosen().is_some_and(|saved| self.is_up(saved))
    }

    fn called(&self, saved: &Saved) -> String {
        let access = self.access(saved).map(title);
        access.unwrap_or_else(|| name(saved))
    }

    fn busy(&self, saved: &Saved) -> bool {
        let access = self.access(saved);
        saved.busy.is_some() || access.is_some_and(|access| access.busy.is_some())
    }

    fn status(&self, saved: &Saved) -> String {
        if self.busy(saved) {
            return String::new();
        }
        match saved.failure {
            Some(failure) => failure.text(),
            None if self.is_up(saved) => gettext("Connected"),
            None => gettext("Not Connected"),
        }
    }

    fn take(&mut self, state: NetworkState, health: ServiceState, sender: &ComponentSender<Self>) {
        let (adapter, on) = (self.state.adapter.clone(), self.on());
        self.state = state;
        self.health = health;
        if adapter != self.state.adapter || on != self.on() {
            self.look(sender);
        }
        let mut adapters = self.state.adapters.iter();
        if !adapters.any(|one| Some(&one.id) == adapter.as_ref())
            && let (Some(handle), Some(id)) = (self.handle.clone(), self.state.adapter.clone())
        {
            relm4::spawn(async move { handle.follow(id).await });
        }
        if self.chosen().is_none() && self.view.detail.is_mapped() {
            self.view.detail.close();
        }
        if self.hidden().is_some_and(|saved| self.is_up(saved)) {
            self.looked_for = None;
        }
        if let Some(saved) = self.hidden()
            && let Some(failure) = saved.failure.filter(|_| saved.busy.is_none())
        {
            let title = format!("{}: {}", name(saved), failure.text());
            let _ = sender.output(Output::Toast(title));
            self.looked_for = None;
        }
    }

    fn look(&mut self, sender: &ComponentSender<Self>) {
        self.looks += 1;
        self.found.clear();
        self.scanning = self.shown && self.on();
        if self.scanning {
            later(SCAN_MS, sender.input_sender(), Input::Looked(self.looks));
            self.ask_for_networks(sender);
        }
    }

    fn ask_for_networks(&self, sender: &ComponentSender<Self>) {
        if let Some(handle) = self.handle.clone() {
            later(RESCAN_MS, sender.input_sender(), Input::Look(self.looks));
            relm4::spawn(async move {
                if let Err(error) = handle.start_scan().await {
                    tracing::debug!(%error, "no scan for networks");
                }
            });
        }
    }

    fn pick(&mut self, at: usize, sender: &ComponentSender<Self>) {
        let Some(adapter) = self.state.adapters.get(at) else {
            return;
        };
        let Some(handle) = self.handle.clone() else {
            self.take(sample(at), ServiceState::Running, sender);
            return;
        };
        let (id, input) = (adapter.id.clone(), sender.input_sender().clone());
        relm4::spawn(async move {
            if let Err(error) = handle.follow(id).await {
                tracing::warn!(%error, "the adapter was not chosen");
            }
            let _ = input.send(Input::Refresh);
        });
    }

    fn flip(&mut self, key: Switch, on: bool, sender: &ComponentSender<Self>) {
        if let Some(on) = self.latest.push(key.clone(), on) {
            self.send(key, on, sender);
        }
    }

    fn send(&mut self, key: Switch, on: bool, sender: &ComponentSender<Self>) {
        let input = sender.input_sender().clone();
        let Some(handle) = self.handle.clone() else {
            match &key {
                Switch::Airplane => self.radios.off = on,
                Switch::Wifi => self.radios.off = false,
                Switch::Autoconnect(id) => {
                    let mut known = self.state.known.iter_mut();
                    if let Some(saved) = known.find(|saved| saved.id == *id) {
                        saved.autoconnect = on;
                    }
                }
                Switch::Metered(_) => {}
            }
            if let (Switch::Airplane | Switch::Wifi, Some(wifi)) = (&key, &mut self.state.wifi) {
                wifi.enabled = on == (key == Switch::Wifi);
            }
            let _ = input.send(Input::Done(key, on, true));
            return;
        };
        let output = sender.output_sender().clone();
        relm4::spawn(async move {
            let answer = match &key {
                Switch::Wifi => handle
                    .set_wifi_enabled(on)
                    .await
                    .map_err(anyhow::Error::from),
                Switch::Airplane => rfkill::block(rfkill::Kind::All, on)
                    .await
                    .map_err(anyhow::Error::from),
                Switch::Autoconnect(id) => handle
                    .set_autoconnect(id.clone(), on)
                    .await
                    .map_err(anyhow::Error::from),
                Switch::Metered(id) => handle
                    .edit(id.clone(), NetworkChange::Metered(on))
                    .await
                    .map_err(anyhow::Error::from),
            };
            if let Err(error) = &answer {
                tracing::warn!("a Wi-Fi setting was refused: {error:#}");
                let _ = output.send(Output::Toast(match key {
                    Switch::Wifi => gettext("Could not switch Wi-Fi"),
                    Switch::Airplane => gettext("Could not switch airplane mode"),
                    _ => gettext("Could not change that setting"),
                }));
            }
            let _ = input.send(Input::Done(key, on, answer.is_ok()));
        });
    }

    fn open(&mut self, id: NetworkId, sender: &ComponentSender<Self>) {
        let (input, output) = (
            sender.input_sender().clone(),
            sender.output_sender().clone(),
        );
        let Some(handle) = self.handle.clone() else {
            let options = NetworkOptions {
                auto_dns: true,
                ..NetworkOptions::default()
            };
            let _ = input.send(Input::Filled(id, Box::new(options)));
            return;
        };
        relm4::spawn(async move {
            match handle.options(id.clone()).await {
                Ok(options) => drop(input.send(Input::Filled(id, Box::new(options)))),
                Err(error) => drop(output.send(Output::Toast(reason(&error)))),
            }
        });
    }

    fn act(&mut self, act: Act, sender: &ComponentSender<Self>) {
        let Some(handle) = self.handle.clone() else {
            self.pretend(act, sender);
            return;
        };
        let act = match act {
            Act::Hidden(name, security) => {
                self.looked_for = Some((name.clone(), security));
                match self.hidden() {
                    Some(saved) => Act::Connect(saved.id.clone()),
                    None => Act::Hidden(name, security),
                }
            }
            act => act,
        };
        let output = sender.output_sender().clone();
        relm4::spawn(async move {
            let answer = match act {
                Act::Join(id) => handle.connect_access_point(id).await,
                Act::Connect(id) => handle.connect_profile(id).await,
                Act::Hidden(name, security) => handle.connect_hidden(name, security).await,
                Act::Disconnect(id) => handle.disconnect(id).await,
                Act::Forget(id) => handle.forget(id).await,
                Act::Hotspot(name, password) => handle.start_hotspot(name, password).await,
            };
            if let Err(error) = answer {
                let _ = output.send(Output::Toast(reason(&error)));
            }
        });
    }

    fn pretend(&mut self, act: Act, sender: &ComponentSender<Self>) {
        let mut state = self.state.clone();
        match act {
            Act::Join(id) | Act::Connect(id) => {
                for access in state.networks.iter_mut().filter(|access| access.id == id) {
                    access.busy = Some(NetworkBusy::Connecting);
                }
                later(CONNECT_MS, sender.input_sender(), Input::Joined(id));
            }
            Act::Hidden(name, security) => {
                let id = NetworkId::new(name.clone());
                state.networks.retain(|access| access.id != id);
                state.networks.push(network(&name, 52, security, false));
                self.state = state;
                self.pretend(Act::Join(id), sender);
                return;
            }
            Act::Disconnect(id) => {
                state.hotspot = None;
                for access in state.networks.iter_mut().filter(|access| access.id == id) {
                    access.active = false;
                    access.address = None;
                }
            }
            Act::Forget(id) => {
                for access in state.networks.iter_mut().filter(|access| access.id == id) {
                    *access = network(id.as_str(), access.strength, access.security, false);
                }
                state.known.retain(|saved| saved.id != id);
            }
            Act::Hotspot(name, _) => {
                state.hotspot = Some(Hotspot {
                    profile: NetworkId::new(name.clone()),
                    name,
                    device: state.adapter.clone(),
                    failure: None,
                });
            }
        }
        self.take(state, ServiceState::Running, sender);
    }

    fn share(&self, id: NetworkId, sender: &ComponentSender<Self>) {
        let (input, output) = (
            sender.input_sender().clone(),
            sender.output_sender().clone(),
        );
        let Some(handle) = self.handle.clone() else {
            let share = Share {
                ssid: id.as_str().to_owned(),
                password: Some("correct horse".to_owned()),
                hidden: false,
            };
            let _ = input.send(Input::Shared(Box::new(share)));
            return;
        };
        relm4::spawn(async move {
            match handle.share(id).await {
                Ok(share) => drop(input.send(Input::Shared(Box::new(share)))),
                Err(error) => {
                    tracing::warn!(%error, "a network was not shared");
                    let _ = output.send(Output::Toast(gettext("The password can't be read")));
                }
            }
        });
    }

    fn show_code(&self, share: &Share) {
        let password = share.password.as_deref();
        let ui = <ShareDialog as relm4::WidgetTemplate>::init(());
        let code = qr::network(&share.ssid, password, share.hidden);
        ui.code.set_paintable(qr::picture(&code).as_ref());
        ui.name.set_subtitle(&share.ssid);
        ui.password.set_subtitle(password.unwrap_or_default());
        ui.password.set_visible(password.is_some());
        ui.present(Some(&*self.view));
    }

    fn ask_for_hotspot(&self, held: Option<&Share>, sender: &ComponentSender<Self>) {
        let ui = <HotspotDialog as relm4::WidgetTemplate>::init(());
        let host = gtk::glib::host_name();
        ui.name
            .set_text(held.map_or(host.as_str(), |held| &held.ssid));
        if let Some(password) = held.and_then(|held| held.password.as_ref()) {
            ui.password.set_text(password);
        }
        let (name, password) = (ui.name.downgrade(), ui.password.downgrade());
        let accept = ui.accept_button().downgrade();
        let check = Rc::new(move || {
            if let (Some(name), Some(password), Some(accept)) =
                (name.upgrade(), password.upgrade(), accept.upgrade())
            {
                accept.set_sensitive(is_hotspot(&name.text(), &password.text()));
            }
        });
        check();
        let checked = Rc::clone(&check);
        ui.name.connect_changed(move |_| checked());
        ui.password.connect_changed(move |_| check());
        let (name, password) = (ui.name.clone(), ui.password.clone());
        let input = sender.input_sender().clone();
        ui.connect_accepted(move |_| {
            let act = Act::Hotspot(name.text().into(), password.text().into());
            let _ = input.send(Input::Act(act));
        });
        ui.present(Some(&*self.view));
    }

    fn item(&self, access: &Access) -> Item {
        let secured = access.security.needs_a_secret();
        let foreign = access.security.is_enterprise() && access.saved.is_none();
        Item {
            subtitle: match access.failure {
                _ if access.busy.is_some() => String::new(),
                _ if access.active => gettext("Connected"),
                Some(failure) => failure.text(),
                None if access.saved.is_some() => gettext("Saved"),
                None if foreign => gettext("Can't be set up here"),
                None => String::new(),
            },
            icon: Some(access.icon_name()),
            mark: secured.then(|| ("network-wireless-encrypted-symbolic", gettext("Secured"))),
            busy: access.busy.is_some(),
            activatable: true,
            opens: access.active,
            sensitive: !foreign,
            ..Item::new(title(access))
        }
    }

    fn render(&mut self) {
        let now = Instant::now();
        self.quiet.set(true);
        let enabled = self.state.wifi.is_some_and(|wifi| wifi.enabled);
        let enabled = self.latest.shown(&Switch::Wifi, enabled, now);
        self.view.enabled.set_active(enabled);
        let off = self.latest.shown(&Switch::Airplane, self.radios.off, now);
        self.view.airplane.set_active(off);
        if let Some((id, automatic)) = self
            .chosen()
            .map(|saved| (saved.id.clone(), saved.autoconnect))
        {
            let key = Switch::Autoconnect(id.clone());
            let automatic = self.latest.shown(&key, automatic, now);
            self.view.autoconnect.set_active(automatic);
            let metered = self.latest.shown(&Switch::Metered(id), self.metered, now);
            self.view.metered.set_active(metered);
        }
        let adapters = &self.state.adapters;
        let names: Vec<String> = adapters.iter().map(label).collect();
        let followed = self.state.adapter.as_ref();
        let at = adapters
            .iter()
            .position(|adapter| Some(&adapter.id) == followed);
        offer(&self.view.adapter, &names, at);
        self.quiet.set(false);
        self.view.adapter.set_visible(names.len() > 1);

        self.found = arrange(&self.found, self.state.networks.iter().map(key));
        let networks = self.found.iter().filter_map(|held| {
            let mut networks = self.state.networks.iter();
            networks.find(|access| key(access) == *held)
        });
        let mut networks: Vec<Item> = networks.map(|access| self.item(access)).collect();
        let hidden = self.hidden().filter(|saved| saved.active);
        if let Some(saved) = hidden.filter(|saved| self.access(saved).is_none()) {
            networks.push(Item {
                busy: true,
                icon: Some("network-wireless-symbolic"),
                ..Item::new(name(saved))
            });
        }
        if networks.is_empty() {
            networks.push(Item::empty(match self.scanning {
                true => gettext("Looking for networks…"),
                false => gettext("No networks found"),
            }));
        }
        self.networks.show(networks);

        let mut mine: Vec<&Saved> = self.state.known.iter().collect();
        mine.sort_by_cached_key(|saved| (name(saved).to_lowercase(), saved.id.clone()));
        let mut saved: Vec<Item> = mine
            .iter()
            .map(|saved| Item {
                subtitle: match saved.failure {
                    Some(failure) if saved.busy.is_none() => failure.text(),
                    _ => String::new(),
                },
                busy: self.busy(saved),
                opens: true,
                ..Item::new(name(saved))
            })
            .collect();
        self.mine = mine.into_iter().map(|saved| saved.id.clone()).collect();
        if saved.is_empty() {
            saved.push(Item::empty(gettext("No saved networks")));
        }
        self.saved.show(saved);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/pages/wifi.rs"]
mod tests;
