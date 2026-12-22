use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Output, prompt};
use crate::cli::Compositor;
use crate::ui::ui;

ui!(View: adw::ToolbarView = "about" {
    version: gtk::Label,
    name: adw::EntryRow,
    compositor: adw::ActionRow,
    copy: adw::ButtonRow,
    export: adw::ActionRow,
    report: adw::ActionRow,
});

ui!(ExportDialog: adw::Dialog = "export" {
    cancel: gtk::Button,
    accept: gtk::Button,
});

pub struct About {
    view: View,
    compositor: &'static str,
}

#[derive(Debug)]
pub enum Input {
    Copy,
    Rename,
    Export,
    Report,
}

pub fn export_dialog(parent: &impl IsA<gtk::Widget>, done: impl Fn(String) + 'static) {
    let ui = <ExportDialog as relm4::WidgetTemplate>::init(());
    prompt(&ui, parent, &ui.cancel, &ui.accept, move || {
        done(gettext("Exporting comes with the configuration writer"));
    });
}

#[relm4::component(pub)]
impl SimpleComponent for About {
    type Init = Compositor;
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
                set_subtitle: model.compositor,
            },
            #[template_child]
            copy {
                connect_activated => Input::Copy,
            },
            #[template_child]
            export {
                connect_activated => Input::Export,
            },
            #[template_child]
            report {
                connect_activated => Input::Report,
            },
        }
    }

    fn init(
        compositor: Compositor,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = About {
            view: root.clone(),
            compositor: match compositor {
                Compositor::Niri => "niri 26.04",
                Compositor::Hyprland => "Hyprland 0.57",
            },
        };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        let _ = match message {
            Input::Copy => {
                let details = format!(
                    "glimpse {}\n{}\n",
                    env!("CARGO_PKG_VERSION"),
                    self.compositor
                );
                self.view.clipboard().set_text(&details);
                sender.output(Output::Toast(gettext("Copied")))
            }
            Input::Rename => sender.output(Output::Toast(gettext("Device name changed"))),
            Input::Export => sender.output(Output::Export),
            Input::Report => sender.output(Output::Toast(gettext(
                "Support reports come with the service checks",
            ))),
        };
    }
}
