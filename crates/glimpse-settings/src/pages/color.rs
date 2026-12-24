use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::Output;
use crate::cli::Compositor;
use crate::item::{Event, Item, List};
use crate::ui::ui;

const DISPLAYS: [&str; 2] = ["Desk Display", "Built-in Display"];

ui!(View: adw::ToolbarView = "color" {
    displays: adw::PreferencesGroup,
    unsupported: adw::PreferencesGroup,
    detail: adw::Dialog,
    profile: adw::ComboRow,
    hdr: adw::SwitchRow,
    sdr: gtk::Scale,
});

pub struct Color {
    view: View,
    selected: usize,
    hdr: [bool; 2],
    list: List,
}

#[derive(Debug)]
pub enum Input {
    Display(Event),
    Hdr(bool),
}

#[relm4::component(pub)]
impl SimpleComponent for Color {
    type Init = Compositor;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            displays {
                set_visible: compositor == Compositor::Hyprland,
            },
            #[template_child]
            unsupported {
                set_visible: compositor == Compositor::Niri,
            },
            #[template_child]
            detail {
                #[watch]
                set_title: DISPLAYS[model.selected],
            },
            #[template_child]
            hdr {
                #[watch]
                set_active: model.hdr[model.selected],
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Hdr(row.is_active()));
                },
            },
            #[template_child]
            sdr {
                #[watch]
                set_sensitive: model.hdr[model.selected],
            },
        }
    }

    fn init(
        compositor: Compositor,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let mut model = Color {
            view: root.clone(),
            selected: 0,
            hdr: [false; 2],
            list: List::new(&root.displays, sender.input_sender(), Input::Display),
        };
        let widgets = view_output!();
        super::choose_file(&root.profile, 3, gettext("Choose a Color Profile"));
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, _: ComponentSender<Self>) {
        match message {
            Input::Display(Event::Activate(at)) => {
                self.selected = at.min(DISPLAYS.len() - 1);
                self.view.detail.present(Some(&*self.view));
            }
            Input::Display(_) => {}
            Input::Hdr(on) => self.hdr[self.selected] = on,
        }
        self.render();
    }
}

impl Color {
    fn render(&mut self) {
        let items = DISPLAYS
            .iter()
            .zip(self.hdr)
            .map(|(name, hdr)| Item {
                value: match hdr {
                    true => gettext("HDR"),
                    false => gettext("Standard"),
                },
                icon: Some("video-display-symbolic"),
                opens: true,
                ..Item::new(*name)
            })
            .collect();
        self.list.show(items);
    }
}
