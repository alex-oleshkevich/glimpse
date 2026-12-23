use std::rc::Rc;

use adw::prelude::*;
use glimpse_config::DesktopColorScheme;
use relm4::prelude::*;
use toml_edit::value;

use super::Output;
use crate::bind::{Bindings, name};
use crate::store::Key;
use crate::ui::ui;

const DESKTOP: Key = &["appearance", "desktop-color-scheme"];
const SPEED: Key = &["appearance", "animation-speed"];

ui!(View: adw::ToolbarView = "appearance" {
    light: gtk::ToggleButton,
    dark: gtk::ToggleButton,
    schedule: adw::ComboRow,
    theme_value: gtk::Label,
    theme: adw::ComboRow,
    variant: adw::EntryRow,
    glimpse_scheme: adw::ComboRow,
    blur: adw::SwitchRow,
    animations: adw::SwitchRow,
    speed_row: adw::ActionRow,
    speed: gtk::Scale,
});

pub struct Appearance;

#[relm4::component(pub)]
impl SimpleComponent for Appearance {
    type Init = Rc<Bindings>;
    type Input = ();
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {}
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        _sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Appearance;
        let widgets = view_output!();
        style(&bindings, &root);
        motion(&bindings, &root);

        let themes = glimpse_config::themes();
        let names: Vec<_> = themes
            .iter()
            .map(|theme| glimpse_utils::clean(theme, 80))
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        root.theme.set_model(Some(&super::choices(&names)));
        root.theme.set_use_markup(false);
        bindings.choice(&root.theme, &["appearance", "theme"], &themes, |config| {
            config.appearance.theme.clone()
        });
        if std::env::var_os("GLIMPSE_THEME").is_some_and(|theme| !theme.is_empty()) {
            root.theme.set_sensitive(false);
            root.theme
                .set_subtitle(&gettextrs::gettext("Set by the GLIMPSE_THEME variable"));
        }
        let label = root.theme_value.clone();
        bindings.store().connect_changed(move |store| {
            label.set_label(&glimpse_utils::clean(&store.config().appearance.theme, 80));
        });
        bindings.entry(&root.variant, &["appearance", "theme-variant"], |config| {
            config.appearance.theme_variant.clone()
        });
        bindings.choice(
            &root.glimpse_scheme,
            &["appearance", "color-scheme"],
            &["dark", "light", "desktop"],
            |config| name(&config.appearance.color_scheme),
        );
        bindings.switch(&root.blur, &["appearance", "blur"], |config| {
            config.appearance.blur
        });
        ComponentParts { model, widgets }
    }
}

fn style(bindings: &Rc<Bindings>, ui: &View) {
    let (light, dark, schedule) = (ui.light.clone(), ui.dark.clone(), ui.schedule.clone());
    let read = (ui.schedule.clone(), ui.dark.clone());
    let title = gettextrs::gettext("Style");
    let changed = bindings.bind_now(
        &ui.schedule,
        &title,
        DESKTOP,
        move |config| {
            let scheme = config.appearance.desktop_color_scheme;
            let night = match scheme {
                DesktopColorScheme::Light => false,
                DesktopColorScheme::Dark => true,
                _ => adw::StyleManager::default().is_dark(),
            };
            light.set_active(!night);
            dark.set_active(night);
            schedule.set_selected(match scheme {
                DesktopColorScheme::Sun => 1,
                DesktopColorScheme::External => 2,
                _ => 0,
            });
        },
        move || {
            Some(value(match (read.0.selected(), read.1.is_active()) {
                (1, _) => "sun",
                (2, _) => "external",
                (_, true) => "dark",
                (_, false) => "light",
            }))
        },
    );
    let pick = Rc::clone(&changed);
    ui.schedule.connect_selected_notify(move |_| {
        pick();
    });
    for button in [&ui.light, &ui.dark] {
        let (store, schedule) = (Rc::clone(bindings.store()), ui.schedule.clone());
        let changed = Rc::clone(&changed);
        button.connect_toggled(move |button| {
            if store.showing() || !button.is_active() {
                return;
            }
            match schedule.selected() {
                0 => {
                    changed();
                }
                _ => schedule.set_selected(0),
            }
        });
    }
    let store = Rc::downgrade(bindings.store());
    adw::StyleManager::default().connect_dark_notify(move |_| {
        if let Some(store) = store.upgrade() {
            store.show();
        }
    });
}

fn speed_at(position: f64) -> f64 {
    (10f64.powf(position) * 100.0).round() / 100.0
}

fn motion(bindings: &Rc<Bindings>, ui: &View) {
    let adjustment = ui.speed.adjustment();
    let title = ui.animations.title();
    let (switch, row, shown) = (
        ui.animations.clone(),
        ui.speed_row.clone(),
        adjustment.clone(),
    );
    let read = (ui.animations.clone(), adjustment.clone());
    let changed = bindings.bind(
        &ui.animations,
        &title,
        SPEED,
        move |config| {
            let speed = config.appearance.animation_speed;
            switch.set_active(speed > 0.0);
            row.set_sensitive(speed > 0.0);
            if speed > 0.0 && speed_at(shown.value()) != speed {
                shown.set_value(speed.log10());
            }
        },
        move || {
            Some(value(match read.0.is_active() {
                true => speed_at(read.1.value()),
                false => 0.0,
            }))
        },
    );
    let switched = Rc::clone(&changed);
    ui.animations.connect_active_notify(move |_| {
        switched();
    });
    adjustment.connect_value_changed(move |_| {
        changed();
    });
}
