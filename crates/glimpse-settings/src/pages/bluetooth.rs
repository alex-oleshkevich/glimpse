use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Output, later, undo};
use crate::item::{Event, Item, List};
use crate::ui::ui;

const CONNECT_MS: u64 = 1600;

ui!(View: adw::ToolbarView = "bluetooth" {
    adapter: adw::ComboRow,
    enabled: adw::SwitchRow,
    visible: adw::SwitchRow,
    paired: adw::PreferencesGroup,
    nearby: adw::PreferencesGroup,
    scanning: adw::Spinner,
    folder: adw::ActionRow,
    detail: adw::Dialog,
    status: adw::ActionRow,
    battery_row: adw::ActionRow,
    battery: gtk::LevelBar,
    battery_value: gtk::Label,
    address: adw::ActionRow,
    name: adw::EntryRow,
    codec: adw::ComboRow,
    toggle: adw::ButtonRow,
    forget: adw::ButtonRow,
});

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    name: String,
    icon: &'static str,
    address: &'static str,
    battery: Option<u32>,
    audio: bool,
    paired: bool,
    connected: bool,
    busy: bool,
}

fn device(
    name: &str,
    icon: &'static str,
    address: &'static str,
    battery: Option<u32>,
    paired: bool,
    connected: bool,
) -> Device {
    Device {
        name: name.into(),
        icon,
        address,
        battery,
        audio: icon.starts_with("audio"),
        paired,
        connected,
        busy: false,
    }
}

pub struct Bluetooth {
    view: View,
    adapters: Vec<Vec<Device>>,
    adapter: usize,
    enabled: bool,
    selected: &'static str,
    paired: List,
    nearby: List,
}

#[derive(Debug, Clone)]
pub enum Input {
    Adapter(u32),
    Enabled(bool),
    Paired(Event),
    Nearby(Event),
    Settled(usize, &'static str),
    Toggle,
    Rename(String),
    Forget,
    Restore(usize, Box<Device>),
}

#[relm4::component(pub)]
impl SimpleComponent for Bluetooth {
    type Init = u8;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            adapter {
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Adapter(row.selected()));
                },
            },
            #[template_child]
            enabled {
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Enabled(row.is_active()));
                },
            },
            #[template_child]
            visible {
                #[watch]
                set_sensitive: model.enabled,
            },
            #[template_child]
            paired {
                #[watch]
                set_visible: model.enabled,
            },
            #[template_child]
            nearby {
                #[watch]
                set_visible: model.enabled,
            },
            #[template_child]
            scanning {
                #[watch]
                set_visible: model.enabled,
            },
            #[template_child]
            detail {
                #[watch]
                set_title: &model.name(),
            },
            #[template_child]
            status {
                #[watch]
                set_subtitle: &model.current().map(Device::status).unwrap_or_default(),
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
                set_subtitle: model.selected,
            },
            #[template_child]
            name {
                connect_apply[sender] => move |row| {
                    sender.input(Input::Rename(row.text().into()));
                },
            },
            #[template_child]
            codec {
                #[watch]
                set_visible: model.current().is_some_and(|device| device.audio),
            },
            #[template_child]
            toggle {
                #[watch]
                set_title: &match model.current().is_some_and(|device| device.connected) {
                    true => gettext("Disconnect"),
                    false => gettext("Connect"),
                },
                #[watch]
                set_sensitive: model.current().is_some_and(|device| !device.busy),
                connect_activated => Input::Toggle,
            },
            #[template_child]
            forget {
                connect_activated => Input::Forget,
            },
        }
    }

    fn init(adapters: u8, root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let mut model = Bluetooth {
            paired: List::new(&root.paired, sender.input_sender(), Input::Paired),
            nearby: List::new(&root.nearby, sender.input_sender(), Input::Nearby),
            view: root.clone(),
            adapters: vec![
                vec![
                    device(
                        "Headphones",
                        "audio-headphones-symbolic",
                        "00:00:5E:00:53:10",
                        Some(82),
                        true,
                        true,
                    ),
                    device(
                        "Mouse",
                        "input-mouse-symbolic",
                        "00:00:5E:00:53:11",
                        Some(34),
                        true,
                        true,
                    ),
                    device(
                        "Keyboard",
                        "input-keyboard-symbolic",
                        "00:00:5E:00:53:12",
                        None,
                        true,
                        false,
                    ),
                    device(
                        "Phone",
                        "phone-symbolic",
                        "00:00:5E:00:53:13",
                        None,
                        false,
                        false,
                    ),
                    device(
                        "Speaker",
                        "audio-speakers-symbolic",
                        "00:00:5E:00:53:14",
                        None,
                        false,
                        false,
                    ),
                ],
                vec![device(
                    "Gamepad",
                    "input-gaming-symbolic",
                    "00:00:5E:00:53:20",
                    Some(60),
                    true,
                    false,
                )],
            ],
            adapter: 0,
            enabled: true,
            selected: "",
        };
        model.adapters.truncate(adapters.into());
        let names = ["Built-in (hci0)", "USB Dongle (hci1)"];
        super::pick_from(&root.adapter, &names[..model.adapters.len()]);
        let widgets = view_output!();
        super::choose_folder(&root.folder, gettext("Save Files To"));
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Adapter(at) => self.adapter = (at as usize).min(self.adapters.len() - 1),
            Input::Enabled(on) => self.enabled = on,
            Input::Paired(Event::Activate(at)) => {
                if let Some(address) = self.address(true, at) {
                    self.selected = address;
                    let name = self.name();
                    self.view.name.set_text(&name);
                    self.view.detail.present(Some(&*self.view));
                }
            }
            Input::Nearby(Event::Activate(at)) => {
                if let Some(address) = self.address(false, at) {
                    self.switch(address, &sender);
                }
            }
            Input::Paired(_) | Input::Nearby(_) => {}
            Input::Settled(adapter, address) => {
                if let Some(device) = self.adapters[adapter]
                    .iter_mut()
                    .find(|device| device.address == address)
                {
                    device.busy = false;
                    device.paired = true;
                    device.connected = !device.connected;
                }
            }
            Input::Toggle => self.switch(self.selected, &sender),
            Input::Rename(name) => {
                if let Some(device) = self.current_mut() {
                    device.name = name;
                }
            }
            Input::Forget => {
                let Some(before) = self.current().cloned() else {
                    return;
                };
                if let Some(device) = self.current_mut() {
                    device.paired = false;
                    device.connected = false;
                }
                self.view.detail.close();
                let title = gettext("Forgot {name}").replace("{name}", &before.name);
                let message = Input::Restore(self.adapter, Box::new(before));
                let _ = sender.output(undo(title, sender.input_sender(), message));
            }
            Input::Restore(adapter, device) => {
                if let Some(held) = self.adapters[adapter]
                    .iter_mut()
                    .find(|held| held.address == device.address)
                {
                    *held = *device;
                }
            }
        }
        self.render();
    }
}

impl Device {
    fn status(&self) -> String {
        match (self.busy, self.connected) {
            (true, _) => String::new(),
            (_, true) => gettext("Connected"),
            _ if self.paired => gettext("Not Connected"),
            _ => String::new(),
        }
    }

    fn item(&self) -> Item {
        Item {
            subtitle: self.status(),
            icon: Some(self.icon),
            value: match (self.connected, self.battery) {
                (true, Some(level)) => format!("{level}\u{202f}%"),
                _ => String::new(),
            },
            busy: self.busy,
            activatable: true,
            opens: self.paired,
            ..Item::new(&self.name)
        }
    }
}

impl Bluetooth {
    fn current(&self) -> Option<&Device> {
        self.adapters[self.adapter]
            .iter()
            .find(|device| device.address == self.selected)
    }

    fn current_mut(&mut self) -> Option<&mut Device> {
        self.adapters[self.adapter]
            .iter_mut()
            .find(|device| device.address == self.selected)
    }

    fn name(&self) -> String {
        self.current()
            .map(|device| device.name.clone())
            .unwrap_or_default()
    }

    fn battery(&self) -> Option<u32> {
        self.current()
            .filter(|device| device.connected)
            .and_then(|device| device.battery)
    }

    fn address(&self, paired: bool, at: usize) -> Option<&'static str> {
        self.adapters[self.adapter]
            .iter()
            .filter(|device| device.paired == paired)
            .nth(at)
            .map(|device| device.address)
    }

    fn switch(&mut self, address: &'static str, sender: &ComponentSender<Self>) {
        let adapter = self.adapter;
        if let Some(device) = self.adapters[adapter]
            .iter_mut()
            .find(|device| device.address == address && !device.busy)
        {
            device.busy = true;
            let message = Input::Settled(adapter, address);
            later(CONNECT_MS, sender.input_sender(), message);
        }
    }

    fn render(&mut self) {
        let (paired, nearby): (Vec<_>, Vec<_>) = self.adapters[self.adapter]
            .iter()
            .partition(|device| device.paired);
        let list = |devices: Vec<&Device>, empty: String| -> Vec<Item> {
            if devices.is_empty() {
                return vec![Item::empty(empty)];
            }
            devices.into_iter().map(Device::item).collect()
        };
        let paired = list(paired, gettext("No paired devices"));
        let nearby = list(nearby, gettext("Looking for devices…"));
        self.paired.show(paired);
        self.nearby.show(nearby);
    }
}
