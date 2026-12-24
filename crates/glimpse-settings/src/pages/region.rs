use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::Output;
use crate::ui::ui;

ui!(View: adw::ToolbarView = "region" {
    banner: adw::Banner,
    language: adw::ComboRow,
    formats: adw::ComboRow,
    date: adw::ActionRow,
    time: adw::ActionRow,
    number: adw::ActionRow,
    currency: adw::ActionRow,
    measure: adw::ActionRow,
    paper: adw::ActionRow,
});

struct Example {
    date: &'static str,
    time: &'static str,
    number: &'static str,
    currency: &'static str,
    metric: bool,
    paper: &'static str,
}

const EXAMPLES: [Example; 5] = [
    Example {
        date: "Tuesday, December 22, 2026",
        time: "2:30 PM",
        number: "1,234,567.89",
        currency: "$1,234.50",
        metric: false,
        paper: "US Letter",
    },
    Example {
        date: "Tuesday, 22 December 2026",
        time: "14:30",
        number: "1,234,567.89",
        currency: "£1,234.50",
        metric: true,
        paper: "A4",
    },
    Example {
        date: "Dienstag, 22. Dezember 2026",
        time: "14:30",
        number: "1.234.567,89",
        currency: "1.234,50 €",
        metric: true,
        paper: "A4",
    },
    Example {
        date: "mardi 22 décembre 2026",
        time: "14:30",
        number: "1 234 567,89",
        currency: "1 234,50 €",
        metric: true,
        paper: "A4",
    },
    Example {
        date: "wtorek, 22 grudnia 2026",
        time: "14:30",
        number: "1 234 567,89",
        currency: "1234,50 zł",
        metric: true,
        paper: "A4",
    },
];

pub struct Region {
    language: (u32, u32),
    formats: (u32, u32),
}

#[derive(Debug)]
pub enum Input {
    Language(u32),
    Formats(u32),
    LogOut,
}

#[relm4::component(pub)]
impl SimpleComponent for Region {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            banner {
                #[watch]
                set_revealed: model.language.0 != model.language.1
                    || model.formats.0 != model.formats.1,
                connect_button_clicked => Input::LogOut,
            },
            #[template_child]
            language {
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Language(row.selected()));
                },
            },
            #[template_child]
            formats {
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Formats(row.selected()));
                },
            },
            #[template_child]
            date {
                #[watch]
                set_subtitle: model.example().date,
            },
            #[template_child]
            time {
                #[watch]
                set_subtitle: model.example().time,
            },
            #[template_child]
            number {
                #[watch]
                set_subtitle: model.example().number,
            },
            #[template_child]
            currency {
                #[watch]
                set_subtitle: model.example().currency,
            },
            #[template_child]
            measure {
                #[watch]
                set_subtitle: &match model.example().metric {
                    true => gettext("Metric"),
                    false => gettext("Imperial"),
                },
            },
            #[template_child]
            paper {
                #[watch]
                set_subtitle: model.example().paper,
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let (language, formats) = (root.language.selected(), root.formats.selected());
        let model = Region {
            language: (language, language),
            formats: (formats, formats),
        };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Language(at) => self.language.0 = at,
            Input::Formats(at) => self.formats.0 = at,
            Input::LogOut => {
                let title = gettext("Logging out comes with the region service");
                let _ = sender.output(Output::Toast(title));
            }
        }
    }
}

impl Region {
    fn example(&self) -> &'static Example {
        &EXAMPLES[(self.formats.0 as usize).min(EXAMPLES.len() - 1)]
    }
}
