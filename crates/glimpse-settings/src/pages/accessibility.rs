use adw::prelude::*;
use relm4::prelude::*;

use super::Output;
use crate::ui::ui;

ui!(View: adw::ToolbarView = "accessibility" {
    motion: adw::SwitchRow,
    scrollbars: adw::SwitchRow,
});

pub struct Accessibility {
    view: View,
}

#[derive(Debug)]
pub enum Input {
    ReduceMotion(bool),
    Scrollbars(bool),
}

#[relm4::component(pub)]
impl SimpleComponent for Accessibility {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            motion {
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::ReduceMotion(row.is_active()));
                },
            },
            #[template_child]
            scrollbars {
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Scrollbars(row.is_active()));
                },
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let model = Accessibility { view: root.clone() };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, _: ComponentSender<Self>) {
        let settings = self.view.settings();
        match message {
            Input::ReduceMotion(on) => settings.set_gtk_enable_animations(!on),
            Input::Scrollbars(on) => settings.set_gtk_overlay_scrolling(!on),
        }
    }
}
