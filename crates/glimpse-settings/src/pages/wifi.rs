use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Output, later, prompt, require, undo};
use crate::ip::ip;
use crate::item::{Event, Item, List};
use crate::ui::ui;

const CONNECT_MS: u64 = 1400;
const SCAN_MS: u64 = 3000;

ui!(View: adw::ToolbarView = "wifi" {
    banner: adw::Banner,
    adapter: adw::ComboRow,
    enabled: adw::SwitchRow,
    airplane: adw::SwitchRow,
    networks: adw::PreferencesGroup,
    scanning: adw::Spinner,
    more: adw::PreferencesGroup,
    saved_count: gtk::Label,
    hidden: adw::ActionRow,
    hotspot: adw::ActionRow,
    saved: adw::PreferencesGroup,
    saved_row: adw::ActionRow,
    saved_dialog: adw::Dialog,
    detail: adw::Dialog,
    status: adw::ActionRow,
    signal: adw::ActionRow,
    security: adw::ActionRow,
    address: adw::ActionRow,
    autoconnect: adw::SwitchRow,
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

ui!(HiddenDialog: adw::Dialog = "wifi_hidden" {
    name: adw::EntryRow,
    security: adw::ComboRow,
    cancel: gtk::Button,
    accept: gtk::Button,
});

ui!(HotspotDialog: adw::Dialog = "wifi_hotspot" {
    name: adw::EntryRow,
    cancel: gtk::Button,
    accept: gtk::Button,
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    Idle,
    Busy,
    Up,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Access {
    name: String,
    signal: u8,
    secure: bool,
    saved: bool,
    auto: bool,
    link: Link,
}

fn access(name: &str, signal: u8, secure: bool, saved: bool, link: Link) -> Access {
    Access {
        name: name.into(),
        signal,
        secure,
        saved,
        auto: true,
        link,
    }
}

impl Access {
    fn icon(&self) -> &'static str {
        match self.signal {
            75.. => "network-wireless-signal-excellent-symbolic",
            50.. => "network-wireless-signal-good-symbolic",
            25.. => "network-wireless-signal-ok-symbolic",
            _ => "network-wireless-signal-weak-symbolic",
        }
    }

    fn strength(&self) -> String {
        match self.signal {
            75.. => gettext("Excellent"),
            50.. => gettext("Good"),
            25.. => gettext("Fair"),
            _ => gettext("Weak"),
        }
    }
}

pub struct Wifi {
    view: View,
    adapters: Vec<Vec<Access>>,
    adapter: usize,
    enabled: bool,
    airplane: bool,
    scanning: bool,
    hotspot: Option<String>,
    selected: Option<String>,
    networks: List,
    saved: List,
}

#[derive(Debug, Clone)]
pub enum Input {
    Adapter(u32),
    Enabled(bool),
    Airplane(bool),
    Network(Event),
    ShowSaved,
    Saved(Event),
    Up(usize, String),
    Scanned,
    Toggle,
    Forget,
    Remember(usize, Box<Access>),
    Autoconnect(bool),
    Hidden,
    Join(String, bool),
    HotspotDialog,
    Hotspot(Option<String>),
    Share,
}

#[relm4::component(pub)]
impl SimpleComponent for Wifi {
    type Init = u8;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            banner {
                set_use_markup: false,
                #[watch]
                set_revealed: model.hotspot.is_some(),
                #[watch]
                set_title: &gettext("Hotspot “{name}” is on")
                    .replace("{name}", model.hotspot.as_deref().unwrap_or_default()),
                connect_button_clicked => Input::Hotspot(None),
            },
            #[template_child]
            adapter {
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Adapter(row.selected()));
                },
            },
            #[template_child]
            enabled {
                #[watch]
                set_active: model.on(),
                #[watch]
                set_sensitive: !model.airplane,
                connect_active_notify[sender] => move |row| {
                    if row.is_sensitive() {
                        sender.input(Input::Enabled(row.is_active()));
                    }
                },
            },
            #[template_child]
            airplane {
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Airplane(row.is_active()));
                },
            },
            #[template_child]
            networks {
                #[watch]
                set_visible: model.on() && model.hotspot.is_none(),
            },
            #[template_child]
            more {
                #[watch]
                set_visible: model.on(),
            },
            #[template_child]
            scanning {
                #[watch]
                set_visible: model.scanning,
            },
            #[template_child]
            saved_row {
                connect_activated => Input::ShowSaved,
            },
            #[template_child]
            saved_count {
                #[watch]
                set_label: &model.known().count().to_string(),
            },
            #[template_child]
            hidden {
                connect_activated => Input::Hidden,
            },
            #[template_child]
            hotspot {
                #[watch]
                set_visible: model.hotspot.is_none(),
                connect_activated => Input::HotspotDialog,
            },
            #[template_child]
            detail {
                #[watch]
                set_title: model.selected.as_deref().unwrap_or_default(),
            },
            #[template_child]
            status {
                #[watch]
                set_subtitle: &model.status(),
            },
            #[template_child]
            signal {
                #[watch]
                set_subtitle: &model.current().map(Access::strength).unwrap_or_default(),
            },
            #[template_child]
            security {
                #[watch]
                set_subtitle: &match model.current().is_some_and(|access| access.secure) {
                    true => gettext("WPA3 Personal"),
                    false => gettext("None"),
                },
            },
            #[template_child]
            address {
                #[watch]
                set_visible: model.connected(),
                set_subtitle: "192.168.1.24",
            },
            #[template_child]
            autoconnect {
                #[watch]
                set_active: model.current().is_some_and(|access| access.auto),
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Autoconnect(row.is_active()));
                },
            },
            #[template_child]
            share {
                #[watch]
                set_visible: model.current().is_some_and(|access| access.saved),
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
                set_sensitive: model.current().is_some_and(|access| access.link != Link::Busy),
                connect_activated => Input::Toggle,
            },
            #[template_child]
            forget {
                #[watch]
                set_visible: model.current().is_some_and(|access| access.saved),
                connect_activated => Input::Forget,
            },
        }
    }

    fn init(adapters: u8, root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let mut model = Wifi {
            networks: List::new(&root.networks, sender.input_sender(), Input::Network),
            saved: List::new(&root.saved, sender.input_sender(), Input::Saved),
            view: root.clone(),
            adapters: vec![
                vec![
                    access("Birch", 88, true, true, Link::Up),
                    access("Cedar", 71, true, false, Link::Idle),
                    access("Linden 5G", 44, true, true, Link::Idle),
                    access("Station Free Wi-Fi", 18, false, false, Link::Idle),
                ],
                vec![
                    access("Birch", 61, true, true, Link::Idle),
                    access("Maple", 35, true, false, Link::Idle),
                ],
            ],
            adapter: 0,
            enabled: true,
            airplane: false,
            scanning: true,
            hotspot: None,
            selected: None,
        };
        model.adapters.truncate(adapters.into());
        let names = ["Built-in Wi-Fi (wlp99s0)", "USB Wi-Fi (wlan1)"];
        super::pick_from(&root.adapter, &names[..model.adapters.len()]);
        let widgets = view_output!();
        let output = sender.output_sender().clone();
        let dialog = root.detail.clone();
        ip!(root).connect(move || {
            dialog.close();
            let _ = output.send(Output::Toast(gettext("IP settings applied")));
        });
        model.render();
        later(SCAN_MS, sender.input_sender(), Input::Scanned);
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Adapter(at) => {
                self.adapter = (at as usize).min(self.adapters.len() - 1);
                self.scan(&sender);
            }
            Input::Enabled(_) if self.airplane => {}
            Input::Enabled(on) => {
                if on && !self.enabled {
                    self.scan(&sender);
                }
                self.enabled = on;
            }
            Input::Airplane(on) => self.airplane = on,
            Input::Network(Event::Activate(at)) => {
                match self.adapters[self.adapter]
                    .get(at)
                    .map(|access| access.link)
                {
                    Some(Link::Up) => self.show_detail(at),
                    Some(Link::Idle) => self.connect(at, &sender),
                    _ => {}
                }
            }
            Input::Network(_) => {}
            Input::ShowSaved => self.view.saved_dialog.present(Some(&*self.view)),
            Input::Saved(Event::Activate(at)) => {
                let known = self.known().nth(at).map(|(at, _)| at);
                if let Some(at) = known {
                    self.show_detail(at);
                }
            }
            Input::Saved(_) => {}
            Input::Up(adapter, name) => {
                for access in &mut self.adapters[adapter] {
                    if access.name == name && access.link == Link::Busy {
                        access.link = Link::Up;
                        access.saved = true;
                    } else if access.link == Link::Up {
                        access.link = Link::Idle;
                    }
                }
            }
            Input::Scanned => self.scanning = false,
            Input::Toggle => {
                let Some(at) = self.position() else { return };
                if self.connected() {
                    self.adapters[self.adapter][at].link = Link::Idle;
                } else {
                    self.connect(at, &sender);
                }
            }
            Input::Forget => {
                let Some(at) = self.position() else { return };
                let before = self.adapters[self.adapter][at].clone();
                let access = &mut self.adapters[self.adapter][at];
                access.saved = false;
                access.link = Link::Idle;
                let title = gettext("Forgot {name}").replace("{name}", &access.name);
                self.view.detail.close();
                let message = Input::Remember(self.adapter, Box::new(before));
                let _ = sender.output(undo(title, sender.input_sender(), message));
            }
            Input::Remember(adapter, access) => {
                if let Some(held) = self.adapters[adapter]
                    .iter_mut()
                    .find(|held| held.name == access.name)
                {
                    *held = *access;
                }
            }
            Input::Autoconnect(on) => {
                if let Some(at) = self.position() {
                    self.adapters[self.adapter][at].auto = on;
                }
            }
            Input::Hidden => {
                let ui = <HiddenDialog as relm4::WidgetTemplate>::init(());
                require(&[&ui.name], &ui.accept);
                let (name, security) = (ui.name.clone(), ui.security.clone());
                prompt(&ui, &*self.view, &ui.cancel, &ui.accept, move || {
                    sender.input(Input::Join(name.text().into(), security.selected() > 0));
                });
            }
            Input::Join(name, secure) => {
                let networks = &mut self.adapters[self.adapter];
                if !networks.iter().any(|access| access.name == name) {
                    networks.push(access(&name, 52, secure, false, Link::Idle));
                }
                let at = networks.iter().position(|access| access.name == name);
                if let Some(at) = at {
                    self.connect(at, &sender);
                }
            }
            Input::HotspotDialog => {
                let ui = <HotspotDialog as relm4::WidgetTemplate>::init(());
                require(&[&ui.name], &ui.accept);
                let name = ui.name.clone();
                prompt(&ui, &*self.view, &ui.cancel, &ui.accept, move || {
                    sender.input(Input::Hotspot(Some(name.text().into())));
                });
            }
            Input::Hotspot(name) => self.hotspot = name,
            Input::Share => {
                let title = gettext("Sharing by QR code comes with the Wi-Fi service");
                let _ = sender.output(Output::Toast(title));
            }
        }
        self.render();
    }
}

impl Wifi {
    fn on(&self) -> bool {
        self.enabled && !self.airplane
    }

    fn known(&self) -> impl Iterator<Item = (usize, &Access)> {
        self.adapters[self.adapter]
            .iter()
            .enumerate()
            .filter(|(_, access)| access.saved)
    }

    fn position(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.adapters[self.adapter]
            .iter()
            .position(|access| access.name == *selected)
    }

    fn current(&self) -> Option<&Access> {
        self.position().map(|at| &self.adapters[self.adapter][at])
    }

    fn connected(&self) -> bool {
        self.current().is_some_and(|access| access.link == Link::Up)
    }

    fn status(&self) -> String {
        match self.current().map(|access| access.link) {
            Some(Link::Up) => gettext("Connected"),
            Some(Link::Busy) => gettext("Connecting"),
            _ => gettext("Not Connected"),
        }
    }

    fn show_detail(&mut self, at: usize) {
        self.selected = self.adapters[self.adapter]
            .get(at)
            .map(|access| access.name.clone());
        self.view.detail.present(Some(&*self.view));
    }

    fn scan(&mut self, sender: &ComponentSender<Self>) {
        self.scanning = true;
        later(SCAN_MS, sender.input_sender(), Input::Scanned);
    }

    fn connect(&mut self, at: usize, sender: &ComponentSender<Self>) {
        for access in &mut self.adapters[self.adapter] {
            if access.link == Link::Busy {
                access.link = Link::Idle;
            }
        }
        let access = &mut self.adapters[self.adapter][at];
        access.link = Link::Busy;
        let message = Input::Up(self.adapter, access.name.clone());
        later(CONNECT_MS, sender.input_sender(), message);
    }

    fn render(&mut self) {
        let networks = self.adapters[self.adapter]
            .iter()
            .map(|access| Item {
                subtitle: match access.link {
                    Link::Up => gettext("Connected"),
                    _ if access.saved => gettext("Saved"),
                    _ => String::new(),
                },
                icon: Some(access.icon()),
                mark: access
                    .secure
                    .then(|| ("network-wireless-encrypted-symbolic", gettext("Secured"))),
                busy: access.link == Link::Busy,
                activatable: true,
                opens: access.link == Link::Up,
                ..Item::new(&access.name)
            })
            .collect();
        self.networks.show(networks);
        let mut saved: Vec<Item> = self
            .known()
            .map(|(_, access)| Item {
                opens: true,
                ..Item::new(&access.name)
            })
            .collect();
        if saved.is_empty() {
            saved.push(Item::empty(gettext("No saved networks")));
        }
        self.saved.show(saved);
    }
}
