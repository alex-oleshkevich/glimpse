use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Output, later, require, reveal, undo};
use crate::ip::ip;
use crate::item::{Act, Event, Item, List};
use crate::ui::ui;
use crate::widgets::{DialogRow, SettingsDialog};

const CONNECT_MS: u64 = 1400;

ui!(View: adw::ToolbarView = "network" {
    wired: adw::PreferencesGroup,
    vpn: adw::PreferencesGroup,
    add_vpn: gtk::Button,
    proxy: adw::ComboRow,
    proxy_value: DialogRow,
    proxy_auto: adw::PreferencesGroup,
    proxy_manual: adw::PreferencesGroup,
    wired_dialog: adw::Dialog,
    status: adw::ActionRow,
    speed: adw::ActionRow,
    address: adw::ActionRow,
    mac: adw::ActionRow,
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

ui!(VpnDialog: SettingsDialog = "vpn" {
    import: adw::ButtonRow,
    name: adw::EntryRow,
    address: adw::EntryRow,
    endpoint: adw::EntryRow,
    public: adw::EntryRow,
});

#[derive(Debug, Clone)]
struct Wired {
    name: &'static str,
    interface: &'static str,
    mac: &'static str,
    cable: bool,
    on: bool,
}

#[derive(Debug, Clone)]
struct Tunnel {
    address: String,
    endpoint: String,
    public: String,
}

#[derive(Debug, Clone)]
pub struct Vpn {
    name: String,
    tunnel: Option<Tunnel>,
    on: bool,
    busy: bool,
}

pub struct Network {
    view: View,
    adapters: Vec<Wired>,
    vpns: Vec<Vpn>,
    selected: usize,
    wired: List,
    vpn: List,
}

#[derive(Debug, Clone)]
pub enum Input {
    Wired(Event),
    Vpn(Event),
    VpnUp(String),
    AddDialog,
    Save(Option<usize>, Box<Vpn>),
    Restore(usize, Box<Vpn>),
}

#[relm4::component(pub)]
impl SimpleComponent for Network {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            add_vpn {
                connect_clicked => Input::AddDialog,
            },
            #[template_child]
            wired_dialog {
                #[watch]
                set_title: model.adapters[model.selected].name,
            },
            #[template_child]
            status {
                #[watch]
                set_subtitle: &model.adapters[model.selected].status(),
            },
            #[template_child]
            speed {
                #[watch]
                set_visible: model.adapters[model.selected].cable,
                set_subtitle: "2.5 Gb/s",
            },
            #[template_child]
            address {
                #[watch]
                set_visible: model.adapters[model.selected].cable && model.adapters[model.selected].on,
                set_subtitle: "192.168.1.30",
            },
            #[template_child]
            mac {
                #[watch]
                set_subtitle: model.adapters[model.selected].mac,
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let mut model = Network {
            view: root.clone(),
            adapters: vec![
                Wired {
                    name: "USB-C Dock",
                    interface: "enp0s20f0u1",
                    mac: "00:00:5E:00:53:01",
                    cable: true,
                    on: true,
                },
                Wired {
                    name: "Built-in Ethernet",
                    interface: "enp4s0",
                    mac: "00:00:5E:00:53:02",
                    cable: false,
                    on: true,
                },
            ],
            vpns: vec![
                Vpn {
                    name: "Home".into(),
                    tunnel: Some(Tunnel {
                        address: "10.0.0.2/32".into(),
                        endpoint: "vpn.example.com:51820".into(),
                        public: "SAMPLE".into(),
                    }),
                    on: false,
                    busy: false,
                },
                Vpn {
                    name: "Work".into(),
                    tunnel: None,
                    on: false,
                    busy: false,
                },
            ],
            selected: 0,
            wired: List::new(&root.wired, sender.input_sender(), Input::Wired),
            vpn: List::new(&root.vpn, sender.input_sender(), Input::Vpn),
        };
        let widgets = view_output!();
        reveal(&root.proxy, &root.proxy_auto, |at| at == 1);
        reveal(&root.proxy, &root.proxy_manual, |at| at == 2);
        let value = root.proxy_value.clone();
        root.proxy.connect_selected_item_notify(move |row| {
            if let Some(name) = row.selected_item().and_downcast::<gtk::StringObject>() {
                value.set_value(name.string().as_str());
            }
        });
        let output = sender.output_sender().clone();
        let dialog = root.wired_dialog.clone();
        ip!(root).connect(move |_| {
            dialog.close();
            let _ = output.send(Output::Toast(gettext("IP settings applied")));
        });
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Wired(Event::Activate(at)) => {
                self.selected = at.min(self.adapters.len() - 1);
                self.view.wired_dialog.present(Some(&*self.view));
            }
            Input::Wired(_) => {}
            Input::Vpn(Event::Switch(at, on)) => {
                if let Some(vpn) = self.vpns.get_mut(at)
                    && vpn.on != on
                {
                    vpn.on = on;
                    vpn.busy = on;
                    let message = Input::VpnUp(vpn.name.clone());
                    later(CONNECT_MS, sender.input_sender(), message);
                }
            }
            Input::Vpn(Event::Act(at, Act::Remove)) if at < self.vpns.len() => {
                let vpn = self.vpns.remove(at);
                let title = gettext("Removed {name}").replace("{name}", &vpn.name);
                let message = Input::Restore(at, Box::new(vpn));
                let _ = sender.output(undo(title, sender.input_sender(), message));
            }
            Input::Vpn(Event::Act(at, Act::Edit))
                if self.vpns.get(at).is_some_and(|vpn| vpn.tunnel.is_some()) =>
            {
                self.edit(Some(at), &sender);
            }
            Input::Vpn(Event::Act(_, Act::Edit)) => {
                let title = gettext("OpenVPN connections are edited in the connection editor");
                let _ = sender.output(Output::Toast(title));
            }
            Input::Vpn(_) => {}
            Input::VpnUp(name) => {
                if let Some(vpn) = self.vpns.iter_mut().find(|vpn| vpn.name == name) {
                    vpn.busy = false;
                }
            }
            Input::AddDialog => self.edit(None, &sender),
            Input::Save(at, vpn) => match at.and_then(|at| self.vpns.get_mut(at)) {
                Some(held) => *held = *vpn,
                None => self.vpns.push(*vpn),
            },
            Input::Restore(at, vpn) => self.vpns.insert(at.min(self.vpns.len()), *vpn),
        }
        self.render();
    }
}

impl Wired {
    fn status(&self) -> String {
        match (self.cable, self.on) {
            (false, _) => gettext("Cable unplugged"),
            (true, true) => gettext("Connected"),
            (true, false) => gettext("Off"),
        }
    }
}

impl Network {
    fn edit(&self, at: Option<usize>, sender: &ComponentSender<Self>) {
        let ui = <VpnDialog as relm4::WidgetTemplate>::init(());
        let held = at.and_then(|at| self.vpns.get(at)).cloned();
        if let Some(vpn) = &held {
            ui.set_title(&gettext("Edit VPN"));
            ui.set_accept_label(gettext("Save"));
            ui.import.set_visible(false);
            ui.name.set_text(&vpn.name);
            if let Some(tunnel) = &vpn.tunnel {
                ui.address.set_text(&tunnel.address);
                ui.endpoint.set_text(&tunnel.endpoint);
                ui.public.set_text(&tunnel.public);
            }
        }
        require(
            &[&ui.name, &ui.address, &ui.endpoint, &ui.public],
            &ui.accept_button(),
        );
        let output = sender.output_sender().clone();
        let parent = self.view.downgrade();
        ui.import.connect_activated(move |_| {
            let window = parent
                .upgrade()
                .and_then(|view| view.root())
                .and_downcast::<gtk::Window>();
            let output = output.clone();
            gtk::FileDialog::builder()
                .title(gettext("Import WireGuard File"))
                .build()
                .open(window.as_ref(), gtk::gio::Cancellable::NONE, move |file| {
                    if file.is_ok() {
                        let title = gettext("Importing comes with the network service");
                        let _ = output.send(Output::Toast(title));
                    }
                });
        });
        let (name, address) = (ui.name.clone(), ui.address.clone());
        let (endpoint, public) = (ui.endpoint.clone(), ui.public.clone());
        let input = sender.input_sender().clone();
        ui.connect_accepted(move |_| {
            let vpn = Vpn {
                name: name.text().into(),
                tunnel: Some(Tunnel {
                    address: address.text().into(),
                    endpoint: endpoint.text().into(),
                    public: public.text().into(),
                }),
                on: held.as_ref().is_some_and(|vpn| vpn.on),
                busy: false,
            };
            let _ = input.send(Input::Save(at, Box::new(vpn)));
        });
        ui.present(Some(&*self.view));
    }

    fn render(&mut self) {
        let wired = self
            .adapters
            .iter()
            .map(|adapter| Item {
                subtitle: format!("{} · {}", adapter.status(), adapter.interface),
                icon: Some("network-wired-symbolic"),
                opens: true,
                ..Item::new(adapter.name)
            })
            .collect();
        self.wired.show(wired);
        let mut vpns: Vec<Item> = self
            .vpns
            .iter()
            .map(|vpn| Item {
                subtitle: match vpn.tunnel {
                    Some(_) => "WireGuard".into(),
                    None => "OpenVPN".into(),
                },
                icon: Some("network-vpn-symbolic"),
                switch: Some(vpn.on),
                busy: vpn.busy,
                menu: vec![
                    (Act::Edit, gettext("Edit…")),
                    (Act::Remove, gettext("Remove")),
                ],
                ..Item::new(&vpn.name)
            })
            .collect();
        if vpns.is_empty() {
            vpns.push(Item::empty(gettext("No VPNs")));
        }
        self.vpn.show(vpns);
    }
}
