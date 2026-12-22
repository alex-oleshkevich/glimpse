use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::{Output, Page};
use crate::ui::ui;

const DATES: [&str; 4] = ["%A, %-d %B", "%a %-d %b", "%Y-%m-%d", ""];

ui!(View: adw::ToolbarView = "lock" {
    preview: gtk::Picture,
    dim: gtk::Box,
    clock: gtk::Label,
    date: gtk::Label,
    background: adw::ComboRow,
    dim_light: gtk::Scale,
    dim_dark: gtk::Scale,
    format: adw::ComboRow,
    date_format: adw::ComboRow,
    lock_now: adw::ActionRow,
    open_power: adw::ButtonRow,
});

pub struct Lock {
    background: u32,
    twelve: bool,
    date: usize,
    dim: [f64; 2],
}

#[derive(Debug)]
pub enum Input {
    Background(u32),
    Format(u32),
    Date(u32),
    Dim(usize, f64),
    LockNow,
    Power,
}

#[relm4::component(pub)]
impl SimpleComponent for Lock {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            preview {
                set_paintable: Some(&super::wallpaper::sample(0)),
                #[watch]
                set_opacity: if model.background == 2 { 0.0 } else { 1.0 },
            },
            #[template_child]
            dim {
                #[watch]
                set_opacity: model.dim[usize::from(adw::StyleManager::default().is_dark())] / 100.0,
            },
            #[template_child]
            clock {
                #[watch]
                set_label: &chrono::Local::now()
                    .format(if model.twelve { "%-I:%M %p" } else { "%H:%M" })
                    .to_string(),
            },
            #[template_child]
            date {
                #[watch]
                set_visible: !DATES[model.date].is_empty(),
                #[watch]
                set_label: &chrono::Local::now().format(DATES[model.date]).to_string(),
            },
            #[template_child]
            background {
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Background(row.selected()));
                },
            },
            #[template_child]
            dim_light {
                connect_value_changed[sender] => move |scale| {
                    sender.input(Input::Dim(0, scale.value()));
                },
            },
            #[template_child]
            dim_dark {
                connect_value_changed[sender] => move |scale| {
                    sender.input(Input::Dim(1, scale.value()));
                },
            },
            #[template_child]
            format {
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Format(row.selected()));
                },
            },
            #[template_child]
            date_format {
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Date(row.selected()));
                },
            },
            #[template_child]
            lock_now {
                connect_activated => Input::LockNow,
            },
            #[template_child]
            open_power {
                connect_activated => Input::Power,
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let model = Lock {
            background: 0,
            twelve: false,
            date: 0,
            dim: [root.dim_light.value(), root.dim_dark.value()],
        };
        let widgets = view_output!();
        super::choose_file(&root.background, 1, gettext("Choose a Picture"));
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Background(at) => self.background = at,
            Input::Format(at) => self.twelve = at == 1,
            Input::Date(at) => self.date = (at as usize).min(DATES.len() - 1),
            Input::Dim(style, dim) => self.dim[style] = dim,
            Input::LockNow => {
                let title = gettext("The screen locks here once the page is connected");
                let _ = sender.output(Output::Toast(title));
            }
            Input::Power => {
                let _ = sender.output(Output::Open(Page::Power, "idle_dialog"));
            }
        }
    }
}
