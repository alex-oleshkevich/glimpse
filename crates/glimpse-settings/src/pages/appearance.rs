use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_compositors::contract::setting;
use glimpse_compositors::model::Setting;
use glimpse_config::DesktopColorScheme;
use gtk4::glib::Variant;
use gtk4::{gio, pango};
use relm4::prelude::*;
use toml_edit::value;

use super::{Lists, Output, Restore};
use crate::bind::{Bindings, name};
use crate::store::Key;
use crate::themes;
use crate::ui::ui;

const DESKTOP: Key = &["appearance", "desktop-color-scheme"];
const SPEED: Key = &["appearance", "animation-speed"];

ui!(View: adw::ToolbarView = "appearance" {
    light: gtk::ToggleButton,
    dark: gtk::ToggleButton,
    schedule: adw::ComboRow,
    theme_value: gtk::Label,
    fonts_value: gtk::Label,
    icons_value: gtk::Label,
    theme: adw::ComboRow,
    variant: adw::EntryRow,
    glimpse_scheme: adw::ComboRow,
    blur: adw::SwitchRow,
    animations: adw::SwitchRow,
    speed_row: adw::ActionRow,
    speed: gtk::Scale,
    fonts: adw::PreferencesGroup,
    interface_row: adw::ActionRow,
    interface: gtk::FontDialogButton,
    document_row: adw::ActionRow,
    document: gtk::FontDialogButton,
    monospace_row: adw::ActionRow,
    monospace: gtk::FontDialogButton,
    text_size: adw::ComboRow,
    icons: adw::PreferencesGroup,
    icon_theme: adw::ComboRow,
    pointer_theme: adw::ComboRow,
    pointer_size: adw::ComboRow,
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
        match themes::settings(bindings.live()) {
            Some(settings) => desktop(&bindings, &settings, &root),
            None => {
                root.fonts.set_sensitive(false);
                root.icons.set_sensitive(false);
            }
        }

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
                .set_subtitle(&gettext("Set by the GLIMPSE_THEME variable"));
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
    let title = gettext("Style");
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

fn desktop(bindings: &Rc<Bindings>, settings: &gio::Settings, ui: &View) {
    for (key, label) in [
        ("font-name", &ui.fonts_value),
        ("icon-theme", &ui.icons_value),
    ] {
        settings.bind(key, label, "label").get_only().build();
    }
    for (row, button, key) in [
        (&ui.interface_row, &ui.interface, "font-name"),
        (&ui.document_row, &ui.document, "document-font-name"),
        (&ui.monospace_row, &ui.monospace, "monospace-font-name"),
    ] {
        keep(bindings, settings, &row.title(), key, None);
        settings
            .bind(key, button, "font-desc")
            .mapping(|font, _| Some(pango::FontDescription::from_string(font.str()?).to_value()))
            .set_mapping(|font, _| {
                let mut font = font.get::<pango::FontDescription>().ok()?;
                font.unset_fields(pango::FontMask::VARIATIONS);
                Some(font.to_str().to_variant())
            })
            .build();
    }

    let sizes = [
        (gettext("Small"), 0.85),
        (gettext("Default"), 1.0),
        (gettext("Large"), 1.25),
        (gettext("Larger"), 1.5),
        (gettext("Largest"), 1.75),
    ];
    let sizes = sizes.map(|(name, size)| (name, size.to_variant()));
    let key = "text-scaling-factor";
    pick(bindings, settings, &ui.text_size, key, None, sizes.into());

    let folders = gtk::IconTheme::for_display(&ui.display()).search_path();
    let named = |wanted| {
        let themes = themes::find(&folders, wanted).into_iter();
        let themes = themes.map(|theme| (glimpse_utils::clean(&theme, 80), theme.to_variant()));
        themes.collect()
    };
    let themes = named(themes::icons);
    pick(
        bindings,
        settings,
        &ui.icon_theme,
        "icon-theme",
        None,
        themes,
    );

    let (row, name) = (&ui.pointer_theme, Some(setting::POINTER_THEME));
    let themes = named(themes::pointers);
    pick(bindings, settings, row, "cursor-theme", name, themes);
    let sizes = [
        (gettext("Default"), 24),
        (gettext("Medium"), 32),
        (gettext("Large"), 48),
        (gettext("Larger"), 64),
        (gettext("Largest"), 96),
    ];
    let sizes = sizes.map(|(name, size)| (name, size.to_variant()));
    let (row, name) = (&ui.pointer_size, Some(setting::POINTER_SIZE));
    pick(bindings, settings, row, "cursor-size", name, sizes.into());

    let icons = ui.icons.clone();
    bindings.compositor().connect_changed(move |compositor| {
        let own = gettext("Windows change. The compositor keeps its own pointer");
        let apart = compositor.notice().map(|_| own);
        icons.set_description(apart.as_deref());
    });
}

fn keep(
    bindings: &Rc<Bindings>,
    settings: &gio::Settings,
    title: &str,
    key: &'static str,
    pointer: Option<&'static str>,
) {
    let both = || (settings.clone(), Rc::clone(bindings.compositor()));
    let ((now, own), (reset, theirs), (held, asked)) = (both(), both(), both());
    bindings.keep(Lists {
        title: title.to_owned(),
        changed: Box::new(move || {
            now.user_value(key).is_some() || pointer.is_some_and(|name| own.changed(name))
        }),
        reset: Rc::new(move || {
            if let Some(name) = pointer {
                theirs.set(name, None);
            }
            reset.reset(key);
        }),
        current: Box::new(move || {
            let (settings, compositor) = (held.clone(), Rc::clone(&asked));
            let before = settings.user_value(key);
            let changed = pointer.filter(|name| compositor.changed(name));
            let changed = changed.map(|name| (name, compositor.value(name)));
            Rc::new(move || {
                if let Some((name, value)) = &changed {
                    compositor.set(name, value.clone());
                }
                match &before {
                    Some(value) => drop(settings.set_value(key, value)),
                    None => settings.reset(key),
                }
            }) as Restore
        }),
    });
}

fn pick(
    bindings: &Rc<Bindings>,
    settings: &gio::Settings,
    row: &adw::ComboRow,
    key: &'static str,
    pointer: Option<&'static str>,
    choices: Vec<(String, Variant)>,
) {
    keep(bindings, settings, &row.title(), key, pointer);
    row.set_sensitive(settings.is_writable(key));
    let (names, values): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let (names, values) = (super::choices(&names), Rc::new(RefCell::new(values)));
    row.set_model(Some(&names));

    let compositor = Rc::clone(bindings.compositor());
    let held = settings.clone();
    let current = Rc::new(move || {
        let own = pointer.filter(|_| compositor.ready());
        let own = own.and_then(|name| compositor.value(name));
        match own {
            Some(Setting::Text(text)) => text.to_variant(),
            Some(Setting::Number(number)) => (number as i32).to_variant(),
            _ => held.value(key),
        }
    });

    let (shown, now, held) = (row.clone(), Rc::clone(&current), Rc::clone(&values));
    let show = Rc::new(move || {
        let value = now();
        let at = held.borrow().iter().position(|held| *held == value);
        let at = at.unwrap_or_else(|| {
            names.append(&match value.get::<f64>() {
                Some(scale) => format!("{:.0} %", scale * 100.0),
                None => glimpse_utils::clean(value.str().unwrap_or(&value.print(false)), 80),
            });
            held.borrow_mut().push(value);
            held.borrow().len() - 1
        });
        shown.set_selected(at as u32);
    });
    show();
    let again = Rc::clone(&show);
    settings.connect_changed(Some(key), move |_, _| again());
    if pointer.is_some() {
        bindings.compositor().connect_changed(move |_| show());
    }

    let (compositor, settings) = (Rc::clone(bindings.compositor()), settings.clone());
    row.connect_selected_notify(move |row| {
        let value = values.borrow().get(row.selected() as usize).cloned();
        let Some(value) = value.filter(|value| *value != current()) else {
            return;
        };
        if let Some(name) = pointer {
            let value = match value.str() {
                Some(text) => Setting::Text(text.to_owned()),
                None => Setting::Number(value.get::<i32>().unwrap_or_default().into()),
            };
            compositor.set(name, Some(value));
        }
        if let Err(error) = settings.set_value(key, &value) {
            tracing::warn!(%error, key, "the desktop setting was not saved");
        }
    });
}
