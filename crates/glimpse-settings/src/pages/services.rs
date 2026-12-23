use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_config::Geolocation;
use glimpse_dbus::clipboard::Clipboard1Proxy;
use glimpse_dbus::settings::SettingsProvider;
use gtk4::gio;
use relm4::prelude::*;
use toml_edit::{Array, Item as Toml, Table, value};

use super::{Output, attempt, later, prompt};
use crate::bind::{Bindings, name, path};
use crate::item::{Event, Item, List};
use crate::store::{Key, Store};
use crate::ui::ui;
use crate::units::{self, Unit, UnitState};

const RESTART_MS: u64 = 1500;
const LOCATION: Key = &["geolocation"];
const DIRECTORY: Key = &["screenshot", "directory"];
const LOCK: &str = "glimpse-lock.service";

ui!(View: adw::ToolbarView = "services" {
    health: adw::PreferencesGroup,
    auto_location: adw::SwitchRow,
    coordinates: adw::ActionRow,
    provider: adw::ComboRow,
    weather_every: adw::SpinRow,
    forecast: adw::SpinRow,
    calendars_value: gtk::Label,
    calendars: adw::PreferencesGroup,
    calendar_every: adw::SpinRow,
    clipboard_value: gtk::Label,
    clipboard: adw::SwitchRow,
    clipboard_options: adw::PreferencesGroup,
    entries: adw::SpinRow,
    images: adw::SwitchRow,
    clear_clipboard: adw::ButtonRow,
    album_art: adw::SwitchRow,
    ignored: adw::EntryRow,
    screenshot_folder: adw::ActionRow,
    file_name: adw::EntryRow,
    editor: adw::ComboRow,
    delay: adw::SpinRow,
    cursor: adw::SwitchRow,
    flash: adw::SwitchRow,
    notify: adw::SwitchRow,
});

ui!(LocationDialog: adw::Dialog = "location" {
    latitude: adw::EntryRow,
    longitude: adw::EntryRow,
    cancel: gtk::Button,
    accept: gtk::Button,
});

pub struct Services {
    view: View,
    store: Rc<Store>,
    units: Vec<Unit>,
    located: Option<(f64, f64)>,
    health: List,
    calendars: List,
}

#[derive(Debug, Clone)]
pub enum Input {
    Show,
    Units(Vec<Unit>),
    Health(Event),
    Restarted(usize),
    Located(Option<(f64, f64)>),
    Automatic(bool),
    Coordinates,
    Place(f64, f64),
    ClearClipboard,
    Folder,
    FolderPicked(PathBuf),
}

fn title(unit: &str) -> Option<String> {
    Some(match unit {
        "glimpse-panel.service" => gettext("Panel"),
        "glimpse-notifications.service" => gettext("Notifications"),
        "glimpse-wallpaper.service" => gettext("Wallpaper"),
        "glimpse-weather.service" => gettext("Weather"),
        "glimpse-calendar.service" => gettext("Calendar"),
        "glimpse-sunset.service" => gettext("Night Light"),
        "glimpse-idle.service" => gettext("Idle"),
        "glimpse-settings-daemon.service" => gettext("Location and Style"),
        LOCK => gettext("Lock Screen"),
        _ => return None,
    })
}

fn sample() -> Vec<Unit> {
    [
        ("glimpse-panel.service", UnitState::Running),
        ("glimpse-notifications.service", UnitState::Running),
        ("glimpse-wallpaper.service", UnitState::Running),
        ("glimpse-weather.service", UnitState::Failed),
        ("glimpse-calendar.service", UnitState::Running),
        ("glimpse-sunset.service", UnitState::Running),
    ]
    .map(|(name, state)| Unit {
        name: name.into(),
        state,
    })
    .into()
}

async fn locate(input: relm4::Sender<Input>) -> zbus::Result<()> {
    let connection = zbus::Connection::session().await?;
    let provider = SettingsProvider::start(connection);
    let mut places = provider.subscribe_location();
    loop {
        let place = places
            .borrow_and_update()
            .as_ref()
            .map(|place| (place.latitude, place.longitude));
        if input.send(Input::Located(place)).is_err() || places.changed().await.is_err() {
            return Ok(());
        }
    }
}

async fn clear_clipboard() -> anyhow::Result<()> {
    let connection = zbus::Connection::session().await?;
    Ok(Clipboard1Proxy::new(&connection).await?.clear().await?)
}

fn degrees(text: &str, limit: f64) -> Option<f64> {
    let text = text.trim().replace(',', ".").replace('−', "-");
    text.parse().ok().filter(|value: &f64| value.abs() <= limit)
}

#[relm4::component(pub)]
impl SimpleComponent for Services {
    type Init = Rc<Bindings>;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            coordinates {
                connect_activated => Input::Coordinates,
            },
            #[template_child]
            clear_clipboard {
                connect_activated => Input::ClearClipboard,
            },
            #[template_child]
            screenshot_folder {
                set_use_markup: false,
                set_subtitle_lines: 1,
                connect_activated => Input::Folder,
            },
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let live = bindings.live();
        let store = Rc::clone(bindings.store());
        let mut model = Services {
            view: root.clone(),
            store: Rc::clone(&store),
            units: if live { Vec::new() } else { sample() },
            located: None,
            health: List::new(&root.health, sender.input_sender(), Input::Health),
            calendars: List::new(&root.calendars, sender.input_sender(), |_| Input::Show),
        };
        let widgets = view_output!();

        bindings.track(&root.auto_location, &gettext("Location"), &[LOCATION]);
        let (input, held) = (sender.input_sender().clone(), Rc::clone(&store));
        root.auto_location.connect_active_notify(move |row| {
            if !held.showing() {
                let _ = input.send(Input::Automatic(row.is_active()));
            }
        });
        weather(&bindings, &root);
        clipboard(&bindings, &root);
        media(&bindings, &root);
        screenshots(&bindings, &root);
        let input = sender.input_sender().clone();
        store.connect_changed(move |_| {
            let _ = input.send(Input::Show);
        });

        if live {
            let input = sender.input_sender().clone();
            relm4::spawn(async move {
                let followed = async {
                    let connection = zbus::Connection::session().await?;
                    units::follow(connection, move |units| {
                        input.send(Input::Units(units)).is_ok()
                    })
                    .await
                };
                if let Err(error) = followed.await {
                    tracing::warn!(%error, "cannot follow the services");
                }
            });
            let input = sender.input_sender().clone();
            relm4::spawn(async move {
                if let Err(error) = locate(input).await {
                    tracing::warn!(%error, "cannot follow the location");
                }
            });
        }
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Show => {}
            Input::Units(units) => {
                self.units = units
                    .into_iter()
                    .filter(|unit| title(&unit.name).is_some())
                    .collect();
            }
            Input::Health(event) => {
                if let Event::Button(at) = event
                    && let Some(unit) = self.units.get_mut(at)
                {
                    unit.state = UnitState::Restarting;
                    let name = unit.name.clone();
                    match self.store.file() {
                        Some(_) => {
                            let failed = gettext("The service could not be restarted");
                            let input = sender.input_sender().clone();
                            attempt(sender.output_sender(), None, failed, async move {
                                let changed = |units| input.send(Input::Units(units)).is_ok();
                                units::restart(&name, changed).await
                            });
                        }
                        None => later(RESTART_MS, sender.input_sender(), Input::Restarted(at)),
                    }
                }
            }
            Input::Restarted(at) => {
                if let Some(unit) = self.units.get_mut(at) {
                    unit.state = UnitState::Running;
                }
            }
            Input::Located(place) => self.located = place,
            Input::Automatic(true) => {
                let mut table = Table::new();
                table.insert("provider", value("geoclue"));
                self.place(table);
            }
            Input::Automatic(false) | Input::Coordinates => self.ask(&sender),
            Input::Place(latitude, longitude) => {
                let mut table = Table::new();
                table.insert("provider", value("manual"));
                table.insert("latitude", value(latitude));
                table.insert("longitude", value(longitude));
                self.place(table);
            }
            Input::ClearClipboard => {
                let done = gettext("Clipboard history cleared");
                let failed = gettext("The clipboard history could not be cleared");
                match self.store.file() {
                    Some(_) => {
                        attempt(
                            sender.output_sender(),
                            Some(done),
                            failed,
                            clear_clipboard(),
                        );
                    }
                    None => {
                        let _ = sender.output(Output::Toast(done));
                    }
                }
            }
            Input::Folder => {
                let window = self.view.root().and_downcast::<gtk::Window>();
                gtk::FileDialog::builder()
                    .title(gettext("Save To"))
                    .build()
                    .select_folder(window.as_ref(), gio::Cancellable::NONE, move |folder| {
                        if let Some(folder) = folder.ok().and_then(|folder| folder.path()) {
                            sender.input(Input::FolderPicked(folder));
                        }
                    });
            }
            Input::FolderPicked(folder) => {
                let _ = self.store.set(vec![(DIRECTORY, Some(path(folder)))]);
            }
        }
        self.render();
    }
}

fn weather(bindings: &Bindings, ui: &View) {
    bindings.choice(
        &ui.provider,
        &["weather", "provider"],
        &["open-meteo", "met-no"],
        |config| name(&config.weather.provider),
    );
    let minutes = |minutes: f64| value((minutes * 60.0).round() as i64);
    let (every, calendar) = (ui.weather_every.clone(), ui.calendar_every.clone());
    bindings.store().connect_changed(move |store| {
        let config = store.config();
        let digits = |seconds: u64| if seconds.is_multiple_of(60) { 0 } else { 2 };
        every.set_digits(digits(config.weather.poll_interval));
        calendar.set_digits(digits(config.calendar.poll_interval));
    });
    bindings.number(
        &ui.weather_every,
        &ui.weather_every.adjustment(),
        &gettext("Weather Updates"),
        &["weather", "poll-interval"],
        |config| config.weather.poll_interval as f64 / 60.0,
        minutes,
    );
    bindings.whole(&ui.forecast, &["weather", "forecast-days"], |config| {
        config.weather.forecast_days.into()
    });
    bindings.number(
        &ui.calendar_every,
        &ui.calendar_every.adjustment(),
        &gettext("Calendar Updates"),
        &["calendar", "poll-interval"],
        |config| config.calendar.poll_interval as f64 / 60.0,
        minutes,
    );
}

fn clipboard(bindings: &Bindings, ui: &View) {
    bindings.switch(&ui.clipboard, &["clipboard", "enabled"], |config| {
        config.clipboard.enabled
    });
    bindings.whole(&ui.entries, &["clipboard", "limit"], |config| {
        config.clipboard.limit as u64
    });
    bindings.switch(&ui.images, &["clipboard", "capture-images"], |config| {
        config.clipboard.capture_images
    });
    ui.clipboard
        .bind_property("active", &ui.clipboard_options, "visible")
        .sync_create()
        .build();
}

fn media(bindings: &Bindings, ui: &View) {
    bindings.switch(&ui.album_art, &["mpris", "fetch-art"], |config| {
        config.mpris.fetch_art
    });
    bindings.entry_as(
        &ui.ignored,
        &["mpris", "ignore"],
        |config| config.mpris.ignore.join(", "),
        |text| {
            let players = text.split(',').map(str::trim);
            Toml::Value(Array::from_iter(players.filter(|player| !player.is_empty())).into())
        },
    );
}

fn screenshots(bindings: &Bindings, ui: &View) {
    bindings.track(
        &ui.screenshot_folder,
        &ui.screenshot_folder.title(),
        &[DIRECTORY],
    );
    bindings.entry(&ui.file_name, &["screenshot", "filename"], |config| {
        config.screenshot.filename.as_str().to_owned()
    });
    bindings.choice(
        &ui.editor,
        &["screenshot", "editor"],
        &["overlay", "window"],
        |config| name(&config.screenshot.editor),
    );
    bindings.whole(&ui.delay, &["screenshot", "delay"], |config| {
        config.screenshot.delay.into()
    });
    bindings.switch(&ui.cursor, &["screenshot", "cursor"], |config| {
        config.screenshot.cursor
    });
    bindings.switch(&ui.flash, &["screenshot", "flash"], |config| {
        config.screenshot.flash
    });
    bindings.switch(&ui.notify, &["screenshot", "notify"], |config| {
        config.screenshot.notify
    });
}

impl Services {
    fn place(&self, table: Table) {
        let _ = self.store.set(vec![(LOCATION, Some(Toml::Table(table)))]);
    }

    fn ask(&self, sender: &ComponentSender<Self>) {
        let ui = <LocationDialog as relm4::WidgetTemplate>::init(());
        let known = match self.store.config().geolocation {
            Geolocation::Manual {
                latitude,
                longitude,
            } => Some((latitude, longitude)),
            Geolocation::Geoclue => self.located,
        };
        if let Some((latitude, longitude)) = known {
            ui.latitude.set_text(&latitude.to_string());
            ui.longitude.set_text(&longitude.to_string());
        }
        let (latitude, longitude) = (ui.latitude.downgrade(), ui.longitude.downgrade());
        let read = move || {
            let latitude = degrees(&latitude.upgrade()?.text(), 90.0)?;
            Some((latitude, degrees(&longitude.upgrade()?.text(), 180.0)?))
        };
        ui.accept.set_sensitive(read().is_some());
        for entry in [&ui.latitude, &ui.longitude] {
            let (accept, read) = (ui.accept.downgrade(), read.clone());
            entry.connect_changed(move |_| {
                if let Some(accept) = accept.upgrade() {
                    accept.set_sensitive(read().is_some());
                }
            });
        }
        let store = Rc::downgrade(&self.store);
        ui.connect_closed(move |_| {
            if let Some(store) = store.upgrade() {
                store.show();
            }
        });
        let input = sender.input_sender().clone();
        prompt(
            &ui,
            &self.view.auto_location,
            &ui.cancel,
            &ui.accept,
            move || {
                if let Some((latitude, longitude)) = read() {
                    let _ = input.send(Input::Place(latitude, longitude));
                }
            },
        );
    }

    fn render(&mut self) {
        let ui = &self.view;
        let config = self.store.config();
        self.store.quietly(|| match config.geolocation {
            Geolocation::Manual {
                latitude,
                longitude,
            } => {
                ui.auto_location.set_active(false);
                ui.coordinates.set_visible(true);
                ui.coordinates
                    .set_subtitle(&format!("{latitude}, {longitude}"));
            }
            Geolocation::Geoclue => {
                ui.auto_location.set_active(true);
                ui.coordinates.set_visible(false);
            }
        });
        let on = config.clipboard.enabled;
        ui.clipboard_value
            .set_label(&if on { gettext("On") } else { gettext("Off") });
        ui.screenshot_folder
            .set_subtitle(&match &config.screenshot.directory {
                Some(folder) => glimpse_utils::clean(&folder.to_string_lossy(), 200),
                None => gettext("Your screenshots folder"),
            });

        let mut health: Vec<Item> = self
            .units
            .iter()
            .filter_map(|unit| Some((title(&unit.name)?, unit)))
            .map(|(title, unit)| Item {
                subtitle: match unit.state {
                    UnitState::Failed => gettext("Stopped unexpectedly"),
                    _ => String::new(),
                },
                icon: Some(match unit.state {
                    UnitState::Failed => "dialog-warning-symbolic",
                    UnitState::Stopped => "media-playback-stop-symbolic",
                    _ => "object-select-symbolic",
                }),
                value: match unit.state {
                    UnitState::Running => gettext("Running"),
                    UnitState::Stopped => gettext("Not Running"),
                    _ => String::new(),
                },
                busy: unit.state == UnitState::Restarting,
                button: (unit.state == UnitState::Failed && unit.name != LOCK)
                    .then(|| gettext("Restart")),
                ..Item::new(title)
            })
            .collect();
        if health.is_empty() {
            health.push(Item::empty(gettext("No services found")));
        }
        self.health.show(health);

        let sources = &config.calendar.sources;
        ui.calendars_value.set_label(&sources.len().to_string());
        let mut calendars: Vec<Item> = sources
            .iter()
            .map(|source| Item {
                icon: Some("x-office-calendar-symbolic"),
                ..Item::new(source.name.as_ref().unwrap_or(&source.id))
            })
            .collect();
        if calendars.is_empty() {
            calendars.push(Item::empty(gettext("No calendars")));
        }
        self.calendars.show(calendars);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/services.rs"]
mod tests;
