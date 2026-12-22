use gettextrs::gettext;
use relm4::prelude::*;

use super::Output;
use crate::ui::ui;

ui!(View: adw::ToolbarView = "privacy" { offline: adw::SwitchRow });

pub struct Privacy;

#[derive(Debug)]
pub enum Input {
    Offline(bool),
}

#[relm4::component(pub)]
impl SimpleComponent for Privacy {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            offline {
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Offline(row.is_active()));
                },
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let model = Privacy;
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        let Input::Offline(on) = message;
        if on {
            let title = gettext("Weather and calendars stop updating");
            let _ = sender.output(Output::Toast(title));
        }
    }
}
