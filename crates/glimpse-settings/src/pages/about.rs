use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use glimpse_dbus::hostname1::Hostname1Proxy;
use relm4::prelude::*;

use super::{Output, attempt};
use crate::bind::fill;
use crate::cli::{Compositor, Sample};
use crate::item::{Event, Item, List};
use crate::live::{self, on_first_map};
use crate::ui::ui;
use crate::units::{self, Unit, UnitState};

const LOCK: &str = "glimpse-lock.service";

ui!(View: adw::ToolbarView = "about" {
    version: gtk::Label,
    name: adw::EntryRow,
    compositor: adw::ActionRow,
    model: adw::ActionRow,
    system: adw::ActionRow,
    copy: adw::ButtonRow,
    services_value: gtk::Label,
    services: adw::PreferencesGroup,
});

#[derive(Debug, Clone, Default)]
pub struct Host {
    name: String,
    model: String,
    system: String,
}

pub struct About {
    view: View,
    live: bool,
    compositor: String,
    host: Host,
    units: Vec<Unit>,
    services: List,
}

#[derive(Debug)]
pub enum Input {
    Copy,
    Rename,
    Host(Host),
    Units(Vec<Unit>),
    Service(Event),
}

fn title(unit: &str) -> Option<String> {
    Some(match unit {
        "glimpse-panel.service" => gettext("Panel"),
        "glimpse-notifications.service" => gettext("Notifications"),
        "glimpse-wallpaper.service" => gettext("Wallpaper"),
        "glimpse-weather.service" => gettext("Weather"),
        "glimpse-calendar.service" => gettext("Calendar"),
        "glimpse-sunset.service" => gettext("Night Light"),
        "glimpse-idle.service" => gettext("Idle"),
        "glimpse-settings-daemon.service" => gettext("Location and Style"),
        LOCK => gettext("Lock Screen"),
        _ => return None,
    })
}

fn sample() -> Vec<Unit> {
    [
        ("glimpse-panel.service", UnitState::Running),
        ("glimpse-notifications.service", UnitState::Running),
        ("glimpse-wallpaper.service", UnitState::Running),
        ("glimpse-weather.service", UnitState::Failed),
        ("glimpse-calendar.service", UnitState::Running),
        ("glimpse-sunset.service", UnitState::Running),
    ]
    .map(|(name, state)| Unit {
        name: name.into(),
        state,
    })
    .into()
}

async fn host() -> zbus::Result<Host> {
    let bus = live::system().await?;
    let proxy = Hostname1Proxy::new(&bus).await?;
    let text = |value: zbus::Result<String>| glimpse_utils::clean(&value.unwrap_or_default(), 120);
    let mut name = text(proxy.pretty_hostname().await);
    if name.is_empty() {
        name = text(proxy.hostname().await);
    }
    let vendor = text(proxy.hardware_vendor().await);
    let model = text(proxy.hardware_model().await);
    Ok(Host {
        name,
        model: format!("{vendor} {model}").trim().to_owned(),
        system: text(proxy.operating_system_pretty_name().await),
    })
}

fn refresh(input: relm4::Sender<Input>) {
    relm4::spawn(async move {
        match host().await {
            Ok(host) => {
                let _ = input.send(Input::Host(host));
            }
            Err(error) => tracing::warn!(%error, "cannot read the system details"),
        }
    });
}

#[relm4::component(pub)]
impl SimpleComponent for About {
    type Init = Sample;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            version {
                set_label: env!("CARGO_PKG_VERSION"),
            },
            #[template_child]
            name {
                connect_apply => Input::Rename,
            },
            #[template_child]
            compositor {
                set_subtitle: &model.compositor,
                set_visible: !model.compositor.is_empty(),
            },
            #[template_child]
            model {
                set_use_markup: false,
                #[watch]
                set_subtitle: &model.host.model,
                #[watch]
                set_visible: !model.host.model.is_empty(),
            },
            #[template_child]
            system {
                set_use_markup: false,
                #[watch]
                set_subtitle: &model.host.system,
                #[watch]
                set_visible: !model.host.system.is_empty(),
            },
            #[template_child]
            copy {
                connect_activated => Input::Copy,
            },
        }
    }

    fn init(
        sample: Sample,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let compositor = match (sample.on, sample.compositor) {
            (true, Compositor::Niri) => "niri 26.04".to_owned(),
            (true, Compositor::Hyprland) => "Hyprland 0.57".to_owned(),
            (false, _) => {
                let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
                glimpse_utils::clean(desktop.rsplit(':').next().unwrap_or_default(), 80)
            }
        };
        let live = !sample.on;
        let model = About {
            view: root.clone(),
            live,
            compositor,
            host: Host::default(),
            units: if live { Vec::new() } else { self::sample() },
            services: List::new(&root.services, sender.input_sender(), Input::Service),
        };
        let widgets = view_output!();
        match model.live {
            true => {
                let input = sender.input_sender().clone();
                on_first_map(&*root, move || {
                    refresh(input.clone());
                    live::spawn("the services", async move {
                        let connection = live::session().await?;
                        units::follow(connection, |units| input.send(Input::Units(units)).is_ok())
                            .await
                    });
                });
            }
            false => sender.input(Input::Host(Host {
                name: "glimpse".into(),
                model: gettext("Example Computer"),
                system: gettext("Example Linux"),
            })),
        }
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Copy => {
                let version = concat!("glimpse ", env!("CARGO_PKG_VERSION"));
                let lines = [
                    version,
                    &self.compositor,
                    &self.host.model,
                    &self.host.system,
                ];
                let lines: Vec<_> = lines.into_iter().filter(|line| !line.is_empty()).collect();
                self.view.clipboard().set_text(&lines.join("\n"));
                let _ = sender.output(Output::Toast(gettext("Copied")));
            }
            Input::Rename => {
                let name = self.view.name.text().to_string();
                let input = sender.input_sender().clone();
                let done = Some(gettext("Device name changed"));
                let failed = gettext("The device name was not changed");
                if self.live {
                    attempt(sender.output_sender(), done, failed, async move {
                        let bus = live::system().await?;
                        let proxy = Hostname1Proxy::new(&bus).await?;
                        let answer = proxy.set_pretty_hostname(&name, true).await;
                        refresh(input);
                        Ok(answer?)
                    });
                }
            }
            Input::Host(host) => {
                fill(&self.view.name, &host.name);
                self.host = host;
            }
            Input::Units(units) => {
                self.units = units
                    .into_iter()
                    .filter(|unit| title(&unit.name).is_some())
                    .collect();
            }
            Input::Service(Event::Button(at)) => self.restart(at, &sender),
            Input::Service(_) => {}
        }
        self.render();
    }
}

impl About {
    fn restart(&mut self, at: usize, sender: &ComponentSender<Self>) {
        let Some(unit) = self.units.get_mut(at) else {
            return;
        };
        if !self.live {
            unit.state = UnitState::Running;
            return;
        }
        unit.state = UnitState::Restarting;
        let (name, input) = (unit.name.clone(), sender.input_sender().clone());
        let failed = gettext("The service could not be restarted");
        attempt(sender.output_sender(), None, failed, async move {
            let changed = |units| input.send(Input::Units(units)).is_ok();
            units::restart(&name, changed).await
        });
    }

    fn render(&mut self) {
        let failed = self.units.iter();
        let failed = failed.filter(|unit| unit.state == UnitState::Failed);
        let failed = failed.count() as u32;
        self.view.services_value.set_label(&match failed {
            0 => String::new(),
            _ => ngettext("{count} failed", "{count} failed", failed)
                .replace("{count}", &failed.to_string()),
        });

        let mut services: Vec<Item> = self
            .units
            .iter()
            .filter_map(|unit| Some((title(&unit.name)?, unit)))
            .map(|(title, unit)| Item {
                subtitle: match unit.state {
                    UnitState::Failed => gettext("Stopped unexpectedly"),
                    _ => String::new(),
                },
                icon: Some(match unit.state {
                    UnitState::Failed => "dialog-warning-symbolic",
                    UnitState::Stopped => "media-playback-stop-symbolic",
                    _ => "object-select-symbolic",
                }),
                value: match unit.state {
                    UnitState::Running => gettext("Running"),
                    UnitState::Stopped => gettext("Not Running"),
                    _ => String::new(),
                },
                busy: unit.state == UnitState::Restarting,
                button: (unit.state == UnitState::Failed && unit.name != LOCK)
                    .then(|| gettext("Restart")),
                ..Item::new(title)
            })
            .collect();
        if services.is_empty() {
            services.push(Item::empty(gettext("No services found")));
        }
        self.services.show(services);
    }
}
