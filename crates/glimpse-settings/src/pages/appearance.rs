use adw::prelude::*;
use relm4::prelude::*;

use super::{Output, reveal};
use crate::ui::ui;

ui!(View: adw::ToolbarView = "appearance" {
    light: gtk::ToggleButton,
    dark: gtk::ToggleButton,
    schedule: adw::ComboRow,
    from: adw::SpinRow,
    to: adw::SpinRow,
    swatch_row: adw::PreferencesRow,
    accent_blue: gtk::ToggleButton,
    accent_teal: gtk::ToggleButton,
    accent_green: gtk::ToggleButton,
    accent_yellow: gtk::ToggleButton,
    accent_orange: gtk::ToggleButton,
    accent_red: gtk::ToggleButton,
    accent_pink: gtk::ToggleButton,
    accent_purple: gtk::ToggleButton,
    accent_slate: gtk::ToggleButton,
    animations: adw::SwitchRow,
    speed_row: adw::ActionRow,
    matching: adw::SwitchRow,
});

pub struct Appearance {
    accent: gtk::CssProvider,
    picked: &'static str,
    matching: bool,
    animations: bool,
}

#[derive(Debug)]
pub enum Input {
    Dark(bool),
    Accent(&'static str),
    Match(bool),
    Animations(bool),
}

#[relm4::component(pub)]
impl SimpleComponent for Appearance {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            swatch_row {
                #[watch]
                set_sensitive: !model.matching,
            },
            #[template_child]
            animations {
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Animations(row.is_active()));
                },
            },
            #[template_child]
            speed_row {
                #[watch]
                set_sensitive: model.animations,
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let accent = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &root.display(),
            &accent,
            gtk::STYLE_PROVIDER_PRIORITY_USER,
        );
        let model = Appearance {
            accent,
            picked: "blue",
            matching: false,
            animations: true,
        };
        let widgets = view_output!();

        let dark = adw::StyleManager::default().is_dark();
        root.light.set_active(!dark);
        root.dark.set_active(dark);
        let input = sender.input_sender().clone();
        root.dark.connect_toggled(move |button| {
            let _ = input.send(Input::Dark(button.is_active()));
        });
        let input = sender.input_sender().clone();
        root.matching.connect_active_notify(move |row| {
            let _ = input.send(Input::Match(row.is_active()));
        });
        reveal(&root.schedule, &root.from, |at| at == 2);
        reveal(&root.schedule, &root.to, |at| at == 2);
        for (name, button) in [
            ("blue", &root.accent_blue),
            ("teal", &root.accent_teal),
            ("green", &root.accent_green),
            ("yellow", &root.accent_yellow),
            ("orange", &root.accent_orange),
            ("red", &root.accent_red),
            ("pink", &root.accent_pink),
            ("purple", &root.accent_purple),
            ("slate", &root.accent_slate),
        ] {
            let input = sender.input_sender().clone();
            button.connect_toggled(move |button| {
                if button.is_active() {
                    let _ = input.send(Input::Accent(name));
                }
            });
        }
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, _: ComponentSender<Self>) {
        match message {
            Input::Dark(dark) => adw::StyleManager::default().set_color_scheme(match dark {
                true => adw::ColorScheme::ForceDark,
                false => adw::ColorScheme::ForceLight,
            }),
            Input::Accent(name) => {
                self.picked = name;
                self.paint();
            }
            Input::Match(on) => {
                self.matching = on;
                self.paint();
            }
            Input::Animations(on) => self.animations = on,
        }
    }
}

impl Appearance {
    fn paint(&self) {
        let name = if self.matching { "purple" } else { self.picked };
        self.accent.load_from_string(&format!(
            ":root {{ --accent-bg-color: var(--accent-{name}); \
             --accent-color: oklab(from var(--accent-bg-color) var(--standalone-color-oklab)); }}"
        ));
    }
}
