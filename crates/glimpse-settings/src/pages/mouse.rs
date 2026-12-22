use adw::prelude::*;
use relm4::prelude::*;

use super::Output;
use crate::ui::ui;

ui!(View: adw::ToolbarView = "mouse" {
    touchpad_enabled: adw::SwitchRow,
    touchpad_taps: adw::PreferencesGroup,
});

pub struct Mouse {
    enabled: bool,
}

#[derive(Debug)]
pub enum Input {
    Enabled(bool),
}

#[relm4::component(pub)]
impl SimpleComponent for Mouse {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            touchpad_enabled {
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Enabled(row.is_active()));
                },
            },
            #[template_child]
            touchpad_taps {
                #[watch]
                set_sensitive: model.enabled,
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let model = Mouse { enabled: true };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, _: ComponentSender<Self>) {
        match message {
            Input::Enabled(enabled) => self.enabled = enabled,
        }
    }
}
