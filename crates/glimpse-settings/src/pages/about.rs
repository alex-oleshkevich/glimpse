use adw::prelude::*;
use gettextrs::gettext;
use glimpse_dbus::hostname1::Hostname1Proxy;
use relm4::prelude::*;

use super::{Output, attempt};
use crate::bind::fill;
use crate::cli::{Compositor, Sample};
use crate::live::{self, on_first_map};
use crate::ui::ui;

ui!(View: adw::ToolbarView = "about" {
    version: gtk::Label,
    name: adw::EntryRow,
    compositor: adw::ActionRow,
    model: adw::ActionRow,
    system: adw::ActionRow,
    copy: adw::ButtonRow,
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
}

#[derive(Debug)]
pub enum Input {
    Copy,
    Rename,
    Host(Host),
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
        let model = About {
            view: root.clone(),
            live: !sample.on,
            compositor,
            host: Host::default(),
        };
        let widgets = view_output!();
        match model.live {
            true => {
                let input = sender.input_sender().clone();
                on_first_map(&*root, || refresh(input));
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
        }
    }
}
